import http from 'node:http'
import crypto from 'node:crypto'
import { spawn, execSync } from 'node:child_process'
import { setTimeout as sleep } from 'node:timers/promises'
import path from 'node:path'
import { createRequire } from 'node:module'

const require = createRequire(import.meta.url)
const pwPath =
  process.env.PW_PATH ||
  '/Users/rizwan/.gemini/antigravity/brain/1629d7ca-b2b4-466a-8cad-7561bbdda6c4/scratch/pw/node_modules/playwright-core'
const { chromium } = require(pwPath)

const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), '..')
const BINARY = path.join(ROOT, 'backend/target/debug/media-blob-kit')
const STATIC_DIR = path.join(ROOT, 'frontend/dist')
const ADMIN_HASH = '$argon2id$v=19$m=19456,t=2,p=1$c29tZXNhbHQxMjM0NTY3OA$4iF/UWVH9NAWbw4ALwG4eQ30Q1IcIbiKRx5R+wUn06Y'

function makePngBytes(width = 4, height = 4, seed = 1) {
  const zlib = require('node:zlib')
  const crcTable = new Uint32Array(256)
  for (let n = 0; n < 256; n++) {
    let c = n
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1
    crcTable[n] = c >>> 0
  }
  const crc32 = (buf) => {
    let c = 0xffffffff
    for (let i = 0; i < buf.length; i++) c = crcTable[(c ^ buf[i]) & 0xff] ^ (c >>> 8)
    return (c ^ 0xffffffff) >>> 0
  }
  const chunk = (type, data) => {
    const len = Buffer.alloc(4)
    len.writeUInt32BE(data.length, 0)
    const t = Buffer.from(type, 'ascii')
    const crcBuf = Buffer.concat([t, data])
    const crc = Buffer.alloc(4)
    crc.writeUInt32BE(crc32(crcBuf), 0)
    return Buffer.concat([len, t, data, crc])
  }
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(width, 0)
  ihdr.writeUInt32BE(height, 4)
  ihdr[8] = 8
  ihdr[9] = 6
  const raw = Buffer.alloc((width * 4 + 1) * height)
  for (let y = 0; y < height; y++) {
    const rowStart = y * (width * 4 + 1)
    raw[rowStart] = 0
    for (let x = 0; x < width; x++) {
      const px = rowStart + 1 + x * 4
      raw[px] = (x * 37 + seed * 13) % 255
      raw[px + 1] = (y * 53 + seed * 29) % 255
      raw[px + 2] = (200 + seed * 7) % 255
      raw[px + 3] = 255
    }
  }
  const idat = zlib.deflateSync(raw)
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', ihdr),
    chunk('IDAT', idat),
    chunk('IEND', Buffer.alloc(0)),
  ])
}

// Isolated private S3-compatible server with AWS SigV4 verification, Range, CopyObject, and fault injection
function createPrivateS3Server({ port, bucketName, accessKeyId, secretAccessKey }) {
  const objects = new Map()
  let getHits = 0
  let putHits = 0
  let failNthPut = null

  const verifyAuth = (req) => {
    const auth = req.headers['authorization']
    const url = new URL(req.url, `http://127.0.0.1:${port}`)
    const queryCred = url.searchParams.get('X-Amz-Credential')
    if (auth && auth.startsWith('AWS4-HMAC-SHA256')) {
      const m = auth.match(/Credential=([^/]+)\//)
      if (!m || m[1] !== accessKeyId) return false
      const dateMatch = auth.match(/Credential=[^/]+\/(\d{8})\/([^/]+)\/s3\/aws4_request/)
      const signedHeadersMatch = auth.match(/SignedHeaders=([^,]+)/)
      const sigMatch = auth.match(/Signature=([0-9a-f]+)/)
      if (!dateMatch || !signedHeadersMatch || !sigMatch) return false
      const [, dateStamp, region] = dateMatch
      const signedHeaders = signedHeadersMatch[1].split(';')
      const canonicalHeaders = signedHeaders
        .map((h) => `${h}:${String(req.headers[h] ?? '').trim()}\n`)
        .join('')
      const qs = [...url.searchParams.entries()]
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`)
        .join('&')
      const payloadHash = req.headers['x-amz-content-sha256'] || 'UNSIGNED-PAYLOAD'
      const canonicalReq = [
        req.method,
        url.pathname,
        qs,
        canonicalHeaders,
        signedHeaders.join(';'),
        payloadHash,
      ].join('\n')
      const scope = `${dateStamp}/${region}/s3/aws4_request`
      const stringToSign = [
        'AWS4-HMAC-SHA256',
        req.headers['x-amz-date'],
        scope,
        crypto.createHash('sha256').update(canonicalReq).digest('hex'),
      ].join('\n')
      const hmac = (k, d) => crypto.createHmac('sha256', k).update(d).digest()
      const kDate = hmac(`AWS4${secretAccessKey}`, dateStamp)
      const kRegion = hmac(kDate, region)
      const kService = hmac(kRegion, 's3')
      const kSigning = hmac(kService, 'aws4_request')
      const expectedSig = crypto.createHmac('sha256', kSigning).update(stringToSign).digest('hex')
      return expectedSig === sigMatch[1]
    }
    if (queryCred) {
      return queryCred.startsWith(`${accessKeyId}/`)
    }
    return false
  }

  const server = http.createServer(async (req, res) => {
    const url = new URL(req.url, `http://127.0.0.1:${port}`)
    if (!verifyAuth(req)) {
      res.writeHead(403, { 'Content-Type': 'application/xml' })
      res.end('<Error><Code>AccessDenied</Code><Message>Access Denied</Message></Error>')
      return
    }

    const parts = url.pathname.replace(/^\/+/, '').split('/')
    const reqBucket = parts[0]
    const key = parts.slice(1).map(decodeURIComponent).join('/')

    if (reqBucket !== bucketName) {
      res.writeHead(404, { 'Content-Type': 'application/xml' })
      res.end('<Error><Code>NoSuchBucket</Code></Error>')
      return
    }

    if (!key) {
      if (req.method === 'HEAD' || req.method === 'GET') {
        res.writeHead(200)
        res.end()
        return
      }
    }

    if (req.method === 'HEAD') {
      const obj = objects.get(key)
      if (!obj) {
        res.writeHead(404)
        res.end()
        return
      }
      res.writeHead(200, {
        'Content-Length': String(obj.body.length),
        'Content-Type': obj.contentType,
        ETag: obj.etag,
      })
      res.end()
      return
    }

    if (req.method === 'GET') {
      const obj = objects.get(key)
      if (!obj) {
        res.writeHead(404, { 'Content-Type': 'application/xml' })
        res.end('<Error><Code>NoSuchKey</Code></Error>')
        return
      }
      getHits += 1
      const range = req.headers['range']
      if (range && range.startsWith('bytes=')) {
        const [startStr, endStr] = range.slice(6).split('-')
        const start = startStr ? Number(startStr) : 0
        const end = endStr ? Math.min(Number(endStr), obj.body.length - 1) : obj.body.length - 1
        const slice = obj.body.subarray(start, end + 1)
        res.writeHead(206, {
          'Content-Type': obj.contentType,
          'Content-Length': String(slice.length),
          'Content-Range': `bytes ${start}-${end}/${obj.body.length}`,
          ETag: obj.etag,
        })
        res.end(slice)
        return
      }
      res.writeHead(200, {
        'Content-Type': obj.contentType,
        'Content-Length': String(obj.body.length),
        ETag: obj.etag,
      })
      res.end(obj.body)
      return
    }

    if (req.method === 'PUT') {
      putHits += 1
      if (failNthPut !== null && putHits === failNthPut) {
        failNthPut = null
        res.writeHead(500, { 'Content-Type': 'application/xml' })
        res.end('<Error><Code>InternalError</Code><Message>Simulated copy interruption</Message></Error>')
        return
      }

      const chunks = []
      for await (const c of req) chunks.push(c)
      const body = Buffer.concat(chunks)
      const md5 = crypto.createHash('md5').update(body).digest('hex')
      const etag = `"${md5}"`
      objects.set(key, {
        body,
        contentType: req.headers['content-type'] || 'application/octet-stream',
        etag,
      })
      res.writeHead(200, { ETag: etag })
      res.end()
      return
    }

    if (req.method === 'DELETE') {
      objects.delete(key)
      res.writeHead(204)
      res.end()
      return
    }

    res.writeHead(405)
    res.end()
  })

  return {
    objects,
    getHits: () => getHits,
    putHits: () => putHits,
    resetPutHits: () => { putHits = 0 },
    failOnNthPut: (n) => { failNthPut = n },
    totalBytes: () => {
      let sum = 0
      for (const o of objects.values()) sum += o.body.length
      return sum
    },
    start: () => new Promise((resolve) => server.listen(port, '127.0.0.1', resolve)),
    stop: () => new Promise((resolve) => server.close(resolve)),
  }
}

function assert(cond, msg) {
  if (!cond) throw new Error(`ASSERTION FAILED: ${msg}`)
}

async function waitForHealth(baseUrl) {
  for (let i = 0; i < 60; i++) {
    try {
      const r = await fetch(`${baseUrl}/health`)
      if (r.ok) return
    } catch {}
    await sleep(300)
  }
  throw new Error('Server did not become healthy in time')
}

function startApp(env) {
  const proc = spawn(BINARY, [], {
    cwd: ROOT,
    env: { ...process.env, ...env },
    stdio: ['ignore', 'pipe', 'pipe'],
  })
  let logs = ''
  proc.stdout.on('data', (d) => { logs += d.toString() })
  proc.stderr.on('data', (d) => { logs += d.toString() })
  return {
    proc,
    getLogs: () => logs,
    stop: async () => {
      if (!proc.killed) {
        proc.kill('SIGTERM')
        await new Promise((res) => {
          proc.once('exit', res)
          setTimeout(() => { proc.kill('SIGKILL'); res() }, 3000)
        })
      }
    },
  }
}

async function apiJson(url, opts = {}) {
  const res = await fetch(url, opts)
  const text = await res.text()
  let json = null
  try { json = JSON.parse(text) } catch {}
  return { status: res.status, ok: res.ok, json, text, headers: res.headers }
}

async function uploadMultipart(url, headers, filename, bytes, mimeType, extraFields = {}) {
  const form = new FormData()
  form.append('file', new Blob([bytes], { type: mimeType }), filename)
  for (const [k, v] of Object.entries(extraFields)) {
    form.append(k, v)
  }
  return apiJson(url, { method: 'POST', headers, body: form })
}

async function run() {
  const pgContainer = `mbk_accept_pg_${Date.now()}`
  const pgPort = 15439
  const s3Port1 = 19101
  const s3Port2 = 19102
  const appPort = 13099
  const baseUrl = `http://127.0.0.1:${appPort}`
  const dbUrl = `postgres://postgres:postgres@127.0.0.1:${pgPort}/mbk_test`

  const s3_1 = createPrivateS3Server({
    port: s3Port1,
    bucketName: 'bucket-alpha',
    accessKeyId: 'ak_alpha_1',
    secretAccessKey: 'sk_alpha_secret_1',
  })
  const s3_2 = createPrivateS3Server({
    port: s3Port2,
    bucketName: 'bucket-beta',
    accessKeyId: 'ak_beta_2',
    secretAccessKey: 'sk_beta_secret_2',
  })

  const baseEnv = {
    HOST: '127.0.0.1',
    PORT: String(appPort),
    DATABASE_URL: dbUrl,
    JWT_SECRET: 'acceptance_jwt_secret_key_must_be_long_32chars',
    STORAGE_ENCRYPTION_KEY: '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef',
    APPROVED_STORAGE_ENDPOINTS: `http://127.0.0.1:${s3Port1},http://127.0.0.1:${s3Port2}`,
    STATIC_DIR,
    WORKER_CONCURRENCY: '2',
    RUST_LOG: 'info',
  }

  let app = null
  let browser = null

  try {
    console.log('Step 1: Seeding previous schema and starting upgraded app with legacy bucket config...')
    await s3_1.start()
    await s3_2.start()

    execSync(
      `docker run -d --rm --name ${pgContainer} -e POSTGRES_PASSWORD=postgres -e POSTGRES_DB=mbk_test -p ${pgPort}:5432 postgres:18-alpine`,
      { stdio: 'ignore' }
    )
    for (let i = 0; i < 40; i++) {
      try {
        execSync(`docker exec ${pgContainer} psql -U postgres -d mbk_test -c "SELECT 1"`, { stdio: 'ignore' })
        break
      } catch {
        await sleep(500)
      }
    }

    const psql = (sql) => {
      execSync(`docker exec -i ${pgContainer} psql -U postgres -d mbk_test -v ON_ERROR_STOP=1`, {
        input: sql,
        stdio: ['pipe', 'pipe', 'pipe'],
      })
    }

    const userId = '11111111-1111-1111-1111-111111111111'
    const legacyProjId = '22222222-2222-2222-2222-222222222222'
    const legacyKeyId = '33333333-3333-3333-3333-333333333333'
    const legacyRawKey = 'mbk_legacy_key_acceptance_001'
    const legacyKeyHash = crypto.createHash('sha256').update(legacyRawKey).digest('hex')
    const img1Id = '44444444-4444-4444-4444-444444444444'
    const img2Id = '55555555-5555-5555-5555-555555555555'

    const img1Bytes = makePngBytes(16, 16, 1)
    const thumbBytes = makePngBytes(8, 8, 2)
    const img1Key = `legacy-project-${legacyProjId}/images/original/${img1Id}.png`
    const thumbKey = `legacy-project-${legacyProjId}/images/thumb/${img1Id}.png`
    const img2Key = `legacy-project-${legacyProjId}/images/original/${img2Id}.png`

    s3_1.objects.set(img1Key, {
      body: img1Bytes,
      contentType: 'image/png',
      etag: `"${crypto.createHash('md5').update(img1Bytes).digest('hex')}"`,
    })
    s3_1.objects.set(thumbKey, {
      body: thumbBytes,
      contentType: 'image/png',
      etag: `"${crypto.createHash('md5').update(thumbBytes).digest('hex')}"`,
    })
    const expectedStep1Bytes = img1Bytes.length + thumbBytes.length

    const thumbLegacyUrl = `http://127.0.0.1:${s3Port1}/bucket-alpha/${thumbKey}`
    const variantsJson = JSON.stringify({ thumb: thumbLegacyUrl })
    const projSettingsJson = JSON.stringify({
      keep_original: true,
      variants: { thumb: { width: 8, height: 8, fit: 'cover', format: 'png', quality: 80 } },
    })

    psql(`
      CREATE TABLE seaql_migrations (version VARCHAR NOT NULL PRIMARY KEY, applied_at BIGINT NOT NULL);
      INSERT INTO seaql_migrations (version, applied_at) VALUES
        ('m20240101_000001_create_user_table', 1700000000),
        ('m20241201_000002_create_refresh_tokens_table', 1700000001),
        ('m20241202_000003_create_projects_table', 1700000002),
        ('m20241202_000004_create_api_keys_table', 1700000003),
        ('m20241204_000005_create_files_table', 1700000004),
        ('m20241204_000006_create_jobs_table', 1700000005),
        ('m20260912_000007_add_quota_to_projects', 1700000006),
        ('m20260912_000008_add_content_hash_to_files', 1700000007),
        ('m20260912_000009_add_retry_fields_to_jobs', 1700000008),
        ('m20260912_000010_add_transforms_total', 1700000009);

      CREATE TABLE users (id UUID PRIMARY KEY, username VARCHAR NOT NULL UNIQUE, password VARCHAR NOT NULL, role VARCHAR NOT NULL, created_at TIMESTAMP NOT NULL);
      CREATE TABLE refresh_tokens (id UUID PRIMARY KEY, user_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE, token_hash VARCHAR NOT NULL UNIQUE, expires_at TIMESTAMP NOT NULL, created_at TIMESTAMP NOT NULL, revoked BOOLEAN NOT NULL DEFAULT FALSE);
      CREATE TABLE projects (id UUID PRIMARY KEY, owner_id UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE, name VARCHAR NOT NULL, description VARCHAR, settings JSON NOT NULL DEFAULT '{}', created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL, deleted_at TIMESTAMP, storage_used_bytes BIGINT NOT NULL DEFAULT 0, storage_limit_bytes BIGINT NOT NULL DEFAULT 5368709120, transforms_used BIGINT NOT NULL DEFAULT 0, transforms_limit BIGINT NOT NULL DEFAULT 10000, transforms_total BIGINT NOT NULL DEFAULT 0);
      CREATE TABLE api_keys (id UUID PRIMARY KEY, project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE, name VARCHAR NOT NULL, key_hash VARCHAR NOT NULL UNIQUE, created_at TIMESTAMP NOT NULL, expires_at TIMESTAMP, is_active BOOLEAN NOT NULL DEFAULT TRUE);
      CREATE TABLE files (id UUID PRIMARY KEY, project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE, s3_key VARCHAR NOT NULL UNIQUE, filename VARCHAR NOT NULL, mime_type VARCHAR NOT NULL, size BIGINT NOT NULL, status VARCHAR NOT NULL, variants_json JSON NOT NULL, created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL, content_hash VARCHAR(64));
      CREATE TABLE jobs (id UUID PRIMARY KEY, file_id UUID NOT NULL REFERENCES files(id) ON DELETE CASCADE, status VARCHAR NOT NULL, payload JSON NOT NULL, created_at TIMESTAMP NOT NULL, updated_at TIMESTAMP NOT NULL, attempt_count INTEGER NOT NULL DEFAULT 0, max_retries INTEGER NOT NULL DEFAULT 3);

      INSERT INTO users VALUES ('${userId}', 'admin', '${ADMIN_HASH}', 'su', NOW() AT TIME ZONE 'utc');
      INSERT INTO projects (id, owner_id, name, description, settings, created_at, updated_at, storage_used_bytes, storage_limit_bytes, transforms_used, transforms_limit, transforms_total)
      VALUES ('${legacyProjId}', '${userId}', 'Legacy Project', 'Upgraded project', '${projSettingsJson}'::json, NOW() AT TIME ZONE 'utc', NOW() AT TIME ZONE 'utc', 9999999, 5368709120, 5, 10000, 5);
      INSERT INTO api_keys (id, project_id, name, key_hash, created_at, is_active)
      VALUES ('${legacyKeyId}', '${legacyProjId}', 'Legacy Key', '${legacyKeyHash}', NOW() AT TIME ZONE 'utc', TRUE);
      INSERT INTO files (id, project_id, s3_key, filename, mime_type, size, status, variants_json, created_at, updated_at, content_hash)
      VALUES
        ('${img1Id}', '${legacyProjId}', '${img1Key}', 'hero-legacy.png', 'image/png', ${img1Bytes.length}, 'ready', '${variantsJson}'::json, NOW() AT TIME ZONE 'utc', NOW() AT TIME ZONE 'utc', '${crypto.createHash('sha256').update(img1Bytes).digest('hex')}'),
        ('${img2Id}', '${legacyProjId}', '${img2Key}', 'missing-orig.png', 'image/png', 12345, 'ready', '{}'::json, NOW() AT TIME ZONE 'utc', NOW() AT TIME ZONE 'utc', 'deadbeef');
    `)

    app = startApp({
      ...baseEnv,
      AWS_REGION: 'us-east-1',
      AWS_ACCESS_KEY_ID: 'ak_alpha_1',
      AWS_SECRET_ACCESS_KEY: 'sk_alpha_secret_1',
      S3_BUCKET_NAME: 'bucket-alpha',
      S3_PROVIDER: 'minio',
      S3_ENDPOINT: `http://127.0.0.1:${s3Port1}`,
    })
    await waitForHealth(baseUrl)

    const loginRes = await apiJson(`${baseUrl}/api/auth/login`, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ username: 'admin', password: 'AdminPass123!' }),
    })
    assert(loginRes.status === 200 && loginRes.json?.access_token, `Admin login failed: ${loginRes.text}`)
    const adminJwt = loginRes.json.access_token
    const jwtHeaders = { Authorization: `Bearer ${adminJwt}`, 'Content-Type': 'application/json' }

    console.log('Step 2: Waiting for automatic reconciliation and verifying legacy key + restart without legacy env vars...')
    let reconDone = false
    for (let i = 0; i < 40; i++) {
      const r = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/reconciliation`, { headers: jwtHeaders })
      if (r.json?.task?.status === 'completed') {
        reconDone = true
        break
      }
      await sleep(300)
    }
    assert(reconDone, 'Automatic reconciliation did not complete in time')

    const bucketsRes = await apiJson(`${baseUrl}/api/buckets`, { headers: jwtHeaders })
    assert(bucketsRes.status === 200 && bucketsRes.json.length === 1, 'Expected 1 imported Default Storage bucket')
    const defaultBucketId = bucketsRes.json[0].id
    assert(bucketsRes.json[0].name === 'Default Storage', 'Expected Default Storage name')

    const projCheck = await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, { headers: jwtHeaders })
    assert(projCheck.json.id === legacyProjId, 'Legacy project ID changed')
    assert(projCheck.json.storage_used_bytes === expectedStep1Bytes, `Expected reconciled bytes ${expectedStep1Bytes}, got ${projCheck.json.storage_used_bytes}`)

    const img1Res = await apiJson(`${baseUrl}/api/files/${img1Id}`, { headers: { 'x-api-key': legacyRawKey } })
    assert(img1Res.status === 200 && img1Res.json.original_exists === true, 'Legacy key read failed on img1')
    assert(img1Res.json.storage.total_bytes === expectedStep1Bytes, 'img1 storage total mismatch')

    const img2Res = await apiJson(`${baseUrl}/api/files/${img2Id}`, { headers: { 'x-api-key': legacyRawKey } })
    assert(img2Res.status === 200 && img2Res.json.original_exists === false && img2Res.json.url === null, 'img2 absent original should not return usable url')

    const delLegacy = await apiJson(`${baseUrl}/api/files/${img1Id}`, { method: 'DELETE', headers: { 'x-api-key': legacyRawKey } })
    assert(delLegacy.status === 403, `Expected 403 for legacy key delete, got ${delLegacy.status}`)
    const dynLegacy = await apiJson(`${baseUrl}/api/files/${img1Id}/variants`, {
      method: 'POST',
      headers: { 'x-api-key': legacyRawKey, 'Content-Type': 'application/json' },
      body: JSON.stringify({ custom1: { width: 10, format: 'webp' } }),
    })
    assert(dynLegacy.status === 403, `Expected 403 for legacy key create_variants, got ${dynLegacy.status}`)

    const legacyUpload = await uploadMultipart(
      `${baseUrl}/api/upload/file`,
      { 'x-api-key': legacyRawKey },
      'legacy-write-ok.txt',
      Buffer.from('legacy write ok'),
      'text/plain'
    )
    assert(legacyUpload.status === 200 && legacyUpload.json.id, `Legacy key write failed: ${legacyUpload.text}`)
    const expectedAfterLegacyWrite = expectedStep1Bytes + Buffer.from('legacy write ok').length

    // Restart WITHOUT legacy storage env vars
    await app.stop()
    app = startApp(baseEnv)
    await waitForHealth(baseUrl)

    const projAfterRestart = await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, { headers: jwtHeaders })
    assert(projAfterRestart.json.bucket_id === defaultBucketId, 'Bucket binding did not survive restart without legacy env vars')
    assert(projAfterRestart.json.storage_used_bytes === expectedAfterLegacyWrite, 'Storage total did not survive restart')

    console.log('Step 3: Testing UI key creation, validation, persistence, and read-only key...')
    browser = await chromium.launch({
      channel: 'chrome',
      headless: true,
    })
    const page = await browser.newPage()
    await page.goto(`${baseUrl}/dashboard/login`, { waitUntil: 'networkidle' })
    await page.fill('input[autocomplete="username"]', 'admin')
    await page.fill('input[type="password"]', 'AdminPass123!')
    await page.click('button[type="submit"]')
    await page.waitForURL('**/dashboard/projects')

    await page.goto(`${baseUrl}/dashboard/media`, { waitUntil: 'networkidle' })
    await page.selectOption('select', legacyProjId)
    await page.waitForTimeout(400)
    const mediaText = await page.textContent('body')
    assert(mediaText.includes('hero-legacy.png'), 'MediaManager did not show legacy file')

    await page.goto(`${baseUrl}/dashboard/projects`, { waitUntil: 'networkidle' })
    await page.click('button:has-text("Keys")')
    await page.fill('input[placeholder*="Key label"]', 'Full Access Key')
    await page.click('input[aria-label="Read Allow"]')
    await page.click('input[aria-label="Write Allow"]')
    await page.click('input[aria-label="Delete Allow"]')
    const createBtnDisabled = await page.isDisabled('button:has-text("Create Key")')
    assert(createBtnDisabled, 'Create Key button should be disabled while one permission is unset')

    const badKeyApi = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/keys`, {
      method: 'POST',
      headers: jwtHeaders,
      body: JSON.stringify({ name: 'Incomplete', permissions: { read: true, write: true, delete: false } }),
    })
    assert(badKeyApi.status >= 400 && badKeyApi.status < 500, `Expected 4xx for incomplete permissions, got ${badKeyApi.status}`)

    await page.click('input[aria-label="Create variants Allow"]')
    await page.fill('div:has(> label:text-is("Max Width (px)")) input', '800')
    await page.fill('div:has(> label:text-is("Max Height (px)")) input', '800')
    await page.fill('div:has(> label:text-is("Custom Variants / Image")) input', '5')
    await page.fill('div:has(> label:text-is("Daily Transforms")) input', '50')
    await page.click('button:has-text("Create Key")')
    await page.waitForSelector('text=New Secret Key Generated')
    const fullKeySecret = await page.inputValue('input[readonly]')
    assert(fullKeySecret.startsWith('mbk_'), 'Failed to read created secret key from UI')

    await page.click('button:has-text("Close")')
    await page.click('button:has-text("Keys")')
    await page.click('button[title="Edit Key Permissions"] >> nth=0')
    const editMaxW = await page.inputValue('div:has(> label:text-is("Max Width (px)")) input')
    assert(editMaxW === '800', `Expected stored max_width 800, got ${editMaxW}`)
    await page.click('button:has-text("Cancel")')

    const roKeyRes = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/keys`, {
      method: 'POST',
      headers: jwtHeaders,
      body: JSON.stringify({
        name: 'Read Only Key',
        permissions: { read: true, write: false, delete: false, create_variants: false },
      }),
    })
    assert(roKeyRes.status === 201, 'Failed to create read-only key')
    const roKey = roKeyRes.json.key
    const roWriteAttempt = await uploadMultipart(
      `${baseUrl}/api/upload/file`,
      { 'x-api-key': roKey },
      'blocked.txt',
      Buffer.from('no'),
      'text/plain'
    )
    assert(roWriteAttempt.status === 403, `Expected 403 for read-only key write, got ${roWriteAttempt.status}`)

    console.log('Step 4: Creating second project with Quick add bucket & enabling managed public delivery...')
    await page.click('button:has-text("Close")')
    await page.click('button:has-text("New Project")')
    const createProjSubmitDisabled = await page.isDisabled('button:has-text("Create Project")')
    assert(createProjSubmitDisabled, 'Create Project should require a bucket')

    await page.fill('input[placeholder*="E-Commerce"]', 'Second Project')
    await page.click('button:has-text("Quick add bucket")')
    await page.fill('input[placeholder*="Primary Media"]', 'Secondary Private Bucket')
    await page.fill('input[placeholder="my-media-bucket"]', 'bucket-beta')
    await page.fill('input[placeholder="https://minio.example.org"]', `http://127.0.0.1:${s3Port2}`)
    await page.fill('input[placeholder="Access Key ID"]', 'ak_beta_2')
    await page.fill('input[placeholder="Secret Access Key"]', 'sk_beta_secret_2')
    await page.click('button:has-text("Verify & Save Bucket")')
    await page.waitForSelector('text=Bucket Connected')
    const draftName = await page.inputValue('input[placeholder*="E-Commerce"]')
    assert(draftName === 'Second Project', 'Quick add bucket lost project draft')
    await page.click('button:has-text("Create Project")')
    await page.waitForSelector('text=Second Project')

    const updPub = await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, {
      method: 'PUT',
      headers: jwtHeaders,
      body: JSON.stringify({ url_mode: 'managed', access_policy: 'public' }),
    })
    assert(updPub.status === 200 && updPub.json.url_mode === 'managed', 'Failed to switch to managed public delivery')

    const managedImg1 = await apiJson(`${baseUrl}/api/files/${img1Id}`, { headers: { 'x-api-key': fullKeySecret } })
    const stableOrigUrl = managedImg1.json.url
    const stableThumbUrl = managedImg1.json.variants.thumb
    assert(stableOrigUrl.includes(`/m/${img1Id}`), `Expected managed URL, got ${stableOrigUrl}`)
    assert(stableThumbUrl.includes(`/m/${img1Id}/thumb`), `Expected managed variant URL, got ${stableThumbUrl}`)

    const mbkGetOrig = await fetch(stableOrigUrl)
    assert(mbkGetOrig.status === 200, 'Managed public original fetch failed')
    const mbkOrigBuf = Buffer.from(await mbkGetOrig.arrayBuffer())
    assert(mbkOrigBuf.equals(img1Bytes), 'Managed original bytes mismatch')

    const anonDirect = await fetch(thumbLegacyUrl)
    assert(anonDirect.status === 403, `Expected 403 for anonymous direct bucket access, got ${anonDirect.status}`)

    console.log('Step 5: Uploading image with inline custom variant, adding variant, duplicate upload, and limit checks...')
    const img3Bytes = makePngBytes(24, 24, 3)
    const upImg3 = await uploadMultipart(
      `${baseUrl}/api/upload/image`,
      { 'x-api-key': fullKeySecret },
      'product.png',
      img3Bytes,
      'image/png',
      {
        custom_variants: JSON.stringify({
          hero: { width: 12, height: 12, fit: 'cover', format: 'webp', quality: 80 },
        }),
      }
    )
    assert(upImg3.status === 200 && upImg3.json.id, `Custom image upload failed: ${upImg3.text}`)
    const img3Id = upImg3.json.id

    let img3Info = null
    for (let i = 0; i < 30; i++) {
      const r = await apiJson(`${baseUrl}/api/files/${img3Id}`, { headers: { 'x-api-key': fullKeySecret } })
      if (r.json?.variant_details?.some((v) => v.name === 'hero' && v.status === 'ready')) {
        img3Info = r.json
        break
      }
      await sleep(300)
    }
    assert(img3Info, 'Inline custom variant hero did not complete')

    const addBadge = await apiJson(`${baseUrl}/api/files/${img3Id}/variants`, {
      method: 'POST',
      headers: { 'x-api-key': fullKeySecret, 'Content-Type': 'application/json' },
      body: JSON.stringify({ badge: { width: 8, height: 8, fit: 'cover', format: 'png', quality: 80 } }),
    })
    assert(addBadge.status === 202, `Expected 202 for additive variant, got ${addBadge.status}: ${addBadge.text}`)

    for (let i = 0; i < 30; i++) {
      const r = await apiJson(`${baseUrl}/api/files/${img3Id}`, { headers: { 'x-api-key': fullKeySecret } })
      if (r.json?.variant_details?.some((v) => v.name === 'badge' && v.status === 'ready')) {
        img3Info = r.json
        break
      }
      await sleep(300)
    }
    assert(img3Info.variants.hero && img3Info.variants.badge, 'Additive variant overwrote existing variants')

    const projBeforeDup = await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, { headers: jwtHeaders })
    const repeatBadge = await apiJson(`${baseUrl}/api/files/${img3Id}/variants`, {
      method: 'POST',
      headers: { 'x-api-key': fullKeySecret, 'Content-Type': 'application/json' },
      body: JSON.stringify({ badge: { width: 8, height: 8, fit: 'cover', format: 'png', quality: 80 } }),
    })
    assert(repeatBadge.status === 200, `Expected 200 for idempotent ready variant, got ${repeatBadge.status}`)

    const dupUpload = await uploadMultipart(
      `${baseUrl}/api/upload/image`,
      { 'x-api-key': fullKeySecret },
      'renamed-product.png',
      img3Bytes,
      'image/png',
      { custom_variants: JSON.stringify({ other: { width: 10, format: 'webp' } }) }
    )
    assert(dupUpload.status === 200 && dupUpload.json.duplicate === true && dupUpload.json.id === img3Id, 'Duplicate upload did not reuse img3')
    const projAfterDup = await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, { headers: jwtHeaders })
    assert(projAfterDup.json.transforms_used === projBeforeDup.json.transforms_used, 'Duplicate/idempotent requests charged transforms')
    assert(projAfterDup.json.storage_used_bytes === projBeforeDup.json.storage_used_bytes, 'Duplicate upload changed storage_used_bytes')

    const excessive = await apiJson(`${baseUrl}/api/files/${img3Id}/variants`, {
      method: 'POST',
      headers: { 'x-api-key': fullKeySecret, 'Content-Type': 'application/json' },
      body: JSON.stringify({ huge: { width: 2000, height: 2000, format: 'webp' } }),
    })
    assert(excessive.status === 400, `Expected 400 for excessive transform, got ${excessive.status}`)

    const missingOrigVar = await apiJson(`${baseUrl}/api/files/${img2Id}/variants`, {
      method: 'POST',
      headers: { 'x-api-key': fullKeySecret, 'Content-Type': 'application/json' },
      body: JSON.stringify({ testv: { width: 100, format: 'webp' } }),
    })
    assert(missingOrigVar.status === 409, `Expected 409 for missing original variant generation, got ${missingOrigVar.status}`)

    console.log('Step 6: Verifying signed and authenticated delivery policies...')
    await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, {
      method: 'PUT',
      headers: jwtHeaders,
      body: JSON.stringify({ access_policy: 'signed' }),
    })
    const anonSignedBlocked = await fetch(`${baseUrl}/m/${img3Id}`)
    assert(anonSignedBlocked.status === 401, 'Anonymous access should fail under signed policy')

    const sigRes = await apiJson(`${baseUrl}/api/files/${img3Id}/signed-url`, {
      method: 'POST',
      headers: { 'x-api-key': fullKeySecret, 'Content-Type': 'application/json' },
      body: JSON.stringify({ expires_in: 60 }),
    })
    assert(sigRes.status === 200 && sigRes.json.url, 'Failed to issue signed URL')
    const sigFetch = await fetch(sigRes.json.url)
    assert(sigFetch.status === 200, 'Valid signed URL failed')
    assert(Buffer.from(await sigFetch.arrayBuffer()).equals(img3Bytes), 'Signed URL bytes mismatch')

    const shortSig = await apiJson(`${baseUrl}/api/files/${img3Id}/signed-url`, {
      method: 'POST',
      headers: { 'x-api-key': fullKeySecret, 'Content-Type': 'application/json' },
      body: JSON.stringify({ expires_in: 1 }),
    })
    await sleep(2100)
    const expiredFetch = await fetch(shortSig.json.url)
    assert(expiredFetch.status === 401, `Expired signed URL should fail with 401, got ${expiredFetch.status}`)

    await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, {
      method: 'PUT',
      headers: jwtHeaders,
      body: JSON.stringify({ access_policy: 'authenticated' }),
    })
    const anonAuthBlocked = await fetch(`${baseUrl}/m/${img3Id}`)
    assert(anonAuthBlocked.status === 401, 'Anonymous access should fail under authenticated policy')
    const keyAuthOk = await fetch(`${baseUrl}/m/${img3Id}`, { headers: { 'x-api-key': roKey } })
    assert(keyAuthOk.status === 200, 'Read-enabled key failed under authenticated policy')

    await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, {
      method: 'PUT',
      headers: jwtHeaders,
      body: JSON.stringify({ access_policy: 'public' }),
    })

    console.log('Step 7: Migrating project to second bucket with interrupted copy and resume...')
    const allBucketsNow = await apiJson(`${baseUrl}/api/buckets`, { headers: jwtHeaders })
    const secondBucket = allBucketsNow.json.find((b) => b.bucket_name === 'bucket-beta')
    assert(secondBucket, 'Second bucket not found')

    s3_2.resetPutHits()
    s3_2.failOnNthPut(2)

    const migStart = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/migrations`, {
      method: 'POST',
      headers: jwtHeaders,
      body: JSON.stringify({ destination_bucket_id: secondBucket.id }),
    })
    assert(migStart.status === 202, `Failed to start migration: ${migStart.text}`)
    const migId = migStart.json.id

    let failedMig = null
    for (let i = 0; i < 40; i++) {
      const mList = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/migrations`, { headers: jwtHeaders })
      const m = mList.json.find((x) => x.id === migId)
      if (m && m.status === 'failed') {
        failedMig = m
        break
      }
      await sleep(250)
    }
    assert(failedMig && failedMig.verified_objects >= 1, `Expected interrupted migration with partial progress, got ${JSON.stringify(failedMig)}`)

    const s3_1HitsBefore = s3_1.getHits()
    const readDuringMig = await fetch(stableOrigUrl)
    assert(readDuringMig.status === 200, 'Read failed during paused migration')
    assert(s3_1.getHits() > s3_1HitsBefore, 'Read during active migration did not serve from source bucket')

    const writeDuringMig = await uploadMultipart(
      `${baseUrl}/api/upload/file`,
      { 'x-api-key': fullKeySecret },
      'paused.txt',
      Buffer.from('paused'),
      'text/plain'
    )
    assert(writeDuringMig.status === 409, `Expected 409 paused write during migration, got ${writeDuringMig.status}`)

    const migResume = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/migrations/${migId}/resume`, {
      method: 'POST',
      headers: jwtHeaders,
    })
    assert(migResume.status === 200, 'Failed to resume migration')

    let completedMig = null
    for (let i = 0; i < 50; i++) {
      const mList = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/migrations`, { headers: jwtHeaders })
      const m = mList.json.find((x) => x.id === migId)
      if (m && m.status === 'completed') {
        completedMig = m
        break
      }
      await sleep(300)
    }
    assert(completedMig, 'Migration did not complete after resume')
    assert(completedMig.retained_source_bytes > 0, 'Source copies were not retained by default')

    const s3_2HitsBefore = s3_2.getHits()
    const afterMoveOrig = await fetch(stableOrigUrl)
    assert(afterMoveOrig.status === 200 && Buffer.from(await afterMoveOrig.arrayBuffer()).equals(img1Bytes), 'Managed URL mismatch after cutover')
    assert(s3_2.getHits() > s3_2HitsBefore, 'Reads after cutover did not hit destination bucket s3_2')
    assert(s3_1.objects.has(img1Key), 'Source copy should still exist in s3_1')

    console.log('Step 8: Writing to destination, deleting with variants, recalculating storage, and verifying isolation...')
    const file4Bytes = Buffer.from('post-migration destination file payload')
    const up4 = await uploadMultipart(
      `${baseUrl}/api/upload/file`,
      { 'x-api-key': fullKeySecret },
      'post-move.txt',
      file4Bytes,
      'text/plain'
    )
    assert(up4.status === 200 && up4.json.id, `Destination upload failed: ${up4.text}`)
    const file4Key = `${legacyProjId}/files/${up4.json.id}.txt`
    assert(s3_2.objects.has(file4Key) && !s3_1.objects.has(file4Key), 'Post-move upload did not land exclusively in destination bucket')

    const delImg3 = await apiJson(`${baseUrl}/api/files/${img3Id}`, {
      method: 'DELETE',
      headers: { 'x-api-key': fullKeySecret },
    })
    assert(delImg3.status === 200, `Failed to delete img3 with fullKey: ${delImg3.text}`)

    const recalc = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/recalculate-storage`, {
      method: 'POST',
      headers: jwtHeaders,
    })
    assert(recalc.status === 202, 'Recalculate storage failed')
    for (let i = 0; i < 40; i++) {
      const r = await apiJson(`${baseUrl}/api/projects/${legacyProjId}/reconciliation`, { headers: jwtHeaders })
      if (r.json?.task?.status === 'completed') break
      await sleep(250)
    }

    const finalProj = await apiJson(`${baseUrl}/api/projects/${legacyProjId}`, { headers: jwtHeaders })
    const actualDestBytes = s3_2.totalBytes()
    assert(
      finalProj.json.storage_used_bytes === actualDestBytes,
      `API storage_used_bytes (${finalProj.json.storage_used_bytes}) != destination S3 bytes (${actualDestBytes})`
    )

    await page.goto(`${baseUrl}/dashboard/projects`, { waitUntil: 'networkidle' })
    const projText = await page.textContent('body')
    assert(projText.includes('Legacy Project') && projText.includes('Second Project'), 'Dashboard missing projects')

    const allProjs = await apiJson(`${baseUrl}/api/projects`, { headers: jwtHeaders })
    const secondProj = allProjs.json.data.find((p) => p.name === 'Second Project')
    assert(secondProj && secondProj.bucket_id === secondBucket.id && secondProj.storage_used_bytes === 0, 'Second project was unexpectedly affected')

    console.log('ACCEPTANCE TEST PASSED: All 8 steps verified cleanly with 0 lost objects or storage discrepancies!')
  } finally {
    if (browser) await browser.close().catch(() => {})
    if (app) await app.stop().catch(() => {})
    await s3_1.stop().catch(() => {})
    await s3_2.stop().catch(() => {})
    try { execSync(`docker rm -f ${pgContainer}`, { stdio: 'ignore' }) } catch {}
  }
}

run().catch((err) => {
  console.error('ACCEPTANCE TEST FAILED:', err)
  process.exit(1)
})
