// Offline NF1 codec and manifest validation from the existing prototype (design/app.js).
// Kept isolated from its application state and browser startup. No game or file access.
function shareCodec(){
  const SHARE_PREFIX = 'NF1.';
  const PAYLOAD_VERSION = 1;
  const MAX_INFLATED = 4 * 1024 * 1024;
  const MANIFEST_SCHEMA = 1;
  const GAME_ID = 'nightreign';

  const MAX_NAME_LENGTH = 80;
  const encoder = new TextEncoder();
  const decoder = new TextDecoder('utf-8', { fatal: true });
  const toHex = (bytes) => [...bytes].map((byte) => byte.toString(16).padStart(2, '0')).join('');

  async function sha256(bytes) {
    if (!globalThis.crypto || !crypto.subtle) {
      throw new Error('当前环境没有 Web Crypto（需要安全上下文），算不了 SHA-256');
    }
    return new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
  }

  /** base64url，无填充。 */
  function base64url(bytes) {
    let binary = '';
    for (let at = 0; at < bytes.length; at += 0x8000) {
      binary += String.fromCharCode.apply(null, bytes.subarray(at, at + 0x8000));
    }
    return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  }

  /** base64url 解码，和 base64 的 URL_SAFE_NO_PAD 一样严格：多余字符、非法尾位都拒绝。 */
  function unbase64url(text) {
    if (!/^[A-Za-z0-9_-]*$/.test(text) || text.length % 4 === 1) return null;
    const padded = text.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (text.length % 4)) % 4);
    const binary = atob(padded);
    const bytes = new Uint8Array(binary.length);
    for (let at = 0; at < binary.length; at++) bytes[at] = binary.charCodeAt(at);
    return base64url(bytes) === text ? bytes : null;
  }

  async function deflateRaw(bytes) {
    const stream = new Blob([bytes]).stream().pipeThrough(new CompressionStream('deflate-raw'));
    return new Uint8Array(await new Response(stream).arrayBuffer());
  }

  /** 解压，输出超过 MAX_INFLATED 就中止（与后端一致）。 */
  async function inflateRaw(bytes) {
    const reader = new Blob([bytes]).stream().pipeThrough(new DecompressionStream('deflate-raw')).getReader();
    const chunks = [];
    let total = 0;
    try {
      for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        total += value.length;
        if (total > MAX_INFLATED) {
          await reader.cancel();
          throw new ShareError('TooLarge');
        }
        chunks.push(value);
      }
    } catch (error) {
      if (error instanceof ShareError) throw error;
      throw new ShareError('Corrupt', '压缩数据损坏');
    }
    const out = new Uint8Array(total);
    let at = 0;
    for (const chunk of chunks) {
      out.set(chunk, at);
      at += chunk.length;
    }
    return out;
  }

  const SHARE_ERRORS = {
    Empty: '分享码为空',
    Prefix: '分享码应以 ' + SHARE_PREFIX + ' 开头',
    Encoding: '分享码不完整或含有无法识别的字符',
    Checksum: '分享码校验失败，可能粘贴不全',
    TooLarge: '分享码内容过大',
  };

  /** 与 share::ShareError 对应；message 就是后端 Display 的文本。 */
  class ShareError extends Error {
    constructor(kind, detail) {
      super(kind === 'Corrupt' ? '分享码内容无法解析：' + detail
        : kind === 'Manifest' ? '分享码里的清单不合法：' + detail
        : SHARE_ERRORS[kind]);
      this.kind = kind;
    }
  }

  /** NF1.<base64url(4 字节校验 + deflate(JSON))>，与 share::encode_share_code 一致。 */
  async function encodeShareCode(manifest) {
    const problem = validateManifest(manifest);
    if (problem) throw new ShareError('Manifest', problem);
    const json = encoder.encode(JSON.stringify({ v: PAYLOAD_VERSION, manifest }));
    const compressed = await deflateRaw(json);
    const checksum = (await sha256(compressed)).subarray(0, 4);
    const body = new Uint8Array(4 + compressed.length);
    body.set(checksum, 0);
    body.set(compressed, 4);
    return SHARE_PREFIX + base64url(body);
  }

  /** 与 share::decode_share_code 一致：忽略空白，核对 4 字节 SHA-256 前缀，再解压、解析、校验清单。 */
  async function decodeShareCode(text) {
    const compact = String(text == null ? '' : text).replace(/\s+/gu, '');
    if (compact === '') throw new ShareError('Empty');
    if (!compact.startsWith(SHARE_PREFIX)) throw new ShareError('Prefix');
    const bytes = unbase64url(compact.slice(SHARE_PREFIX.length).replace(/=+$/, ''));
    if (!bytes || bytes.length < 4) throw new ShareError('Encoding');
    const compressed = bytes.subarray(4);
    const checksum = (await sha256(compressed)).subarray(0, 4);
    if (!checksum.every((byte, at) => byte === bytes[at])) throw new ShareError('Checksum');
    let json;
    try {
      json = decoder.decode(await inflateRaw(compressed));
    } catch (error) {
      if (error instanceof ShareError) throw error;
      throw new ShareError('Corrupt', '不是合法的清单');
    }
    let payload;
    try {
      payload = JSON.parse(json);
    } catch {
      throw new ShareError('Corrupt', '不是合法的清单');
    }
    if (shapeProblem(payload)) throw new ShareError('Corrupt', '不是合法的清单');
    if (payload.v !== PAYLOAD_VERSION) throw new ShareError('Corrupt', '不支持的分享码版本 ' + payload.v);
    const manifest = withDefaults(payload.manifest);
    const problem = validateManifest(manifest);
    if (problem) throw new ShareError('Manifest', problem);
    return manifest;
  }


  const exact = (source) => new RegExp('^(?:' + source + ')(?![^])');

  const BLOB_ID = exact('[0-9a-fA-F]{64}');
  const PACK_ID = exact('[a-z0-9][a-z0-9_-]{1,31}');

  const present = (value) => value != null;
  const countChars = (text) => [...text].length;
  const isSafeRelativePath = (path) =>
    path !== '' && !path.startsWith('/') && !path.includes('\\') && !path.includes(':') && !path.split('/').includes('..');

  /** ids::PackId::new */
  function packIdProblem(value) {
    if (typeof value !== 'string' || value === '') return '整合包标识不能为空';
    return PACK_ID.test(value) ? null
      : '整合包标识 ' + JSON.stringify(value) + ' 不合法：只能用小写字母、数字、连字符和下划线，以字母或数字开头，长度 2 到 32';
  }


  /** library::BlobId::parse */
  function parseBlobId(value) {
    return typeof value === 'string' && BLOB_ID.test(value) ? value.toLowerCase() : null;
  }

  /** manifest::ModEntry::source */
  function modSource(entry) {
    const problem = (text) => 'Mod ' + JSON.stringify(entry.name) + '：' + text;
    if (entry.source === 'nexus') {
      if (present(entry.path)) return { problem: problem('来源是 nexus 时不应有 path') };
      const domain = present(entry.domain) && entry.domain.trim() !== '' ? entry.domain : null;
      if (!domain) return { problem: problem('来源是 nexus 时必须写 domain') };
      if (!present(entry.mod_id)) return { problem: problem('来源是 nexus 时必须写 mod_id') };
      if (!present(entry.file_id)) return { problem: problem('来源是 nexus 时必须写 file_id') };
      if (entry.mod_id === 0 || entry.file_id === 0) return { problem: problem('mod_id 和 file_id 必须大于 0') };
      return { source: { domain, modId: entry.mod_id, fileId: entry.file_id } };
    }
    if (present(entry.domain) || present(entry.mod_id) || present(entry.file_id)) {
      return { problem: problem('来源是 bundled 时不应有 domain、mod_id、file_id') };
    }
    if (!present(entry.path)) return { problem: problem('来源是 bundled 时必须写 path') };
    if (!isSafeRelativePath(entry.path)) {
      return { problem: problem('path 必须是相对整合包根目录的路径，用正斜杠，不能包含 .. 或盘符') };
    }
    return { source: { path: entry.path } };
  }

  /** manifest::ModEntry::origin_label */
  function originLabel(entry) {
    const { source, problem } = modSource(entry);
    if (problem) return '来源有误';
    return entry.source === 'nexus' ? 'N 网 · Mod ' + source.modId + ' · 文件 ' + source.fileId : '随包 · ' + source.path;
  }


  /** manifest::PackManifest::validate。返回第一条问题（后端 ManifestError 的 Display 文本），没有则返回 null。 */
  function validateManifest(manifest) {
    const pack = manifest.pack;
    const idProblem = packIdProblem(pack.id);
    if (idProblem) return '整合包标识不合法：' + idProblem;
    if (pack.schema !== MANIFEST_SCHEMA) {
      return '清单格式版本 ' + pack.schema + ' 不受支持（当前支持 ' + MANIFEST_SCHEMA + '）';
    }
    if (pack.name.trim() === '') return '[pack] name 不能为空';
    if (countChars(pack.name) > MAX_NAME_LENGTH) return '[pack] name 过长（最多 ' + MAX_NAME_LENGTH + ' 个字符）';
    for (const field of ['version', 'game_version', 'me3_version']) {
      if (pack[field].trim() === '') return '[pack] ' + field + ' 不能为空';
      if (/\s/u.test(pack[field])) return '[pack] ' + field + ' 不能包含空白字符';
    }

    const names = new Set();
    const sources = new Set();
    for (const entry of manifest.mods) {
      const label = 'Mod ' + JSON.stringify(entry.name);
      if (entry.name.trim() === '') return label + '：名称不能为空';
      if (countChars(entry.name) > MAX_NAME_LENGTH) return label + '：名称过长（最多 ' + MAX_NAME_LENGTH + ' 个字符）';
      const nameKey = entry.name.trim().toLowerCase();
      if (names.has(nameKey)) return 'Mod 名重复：' + JSON.stringify(entry.name);
      names.add(nameKey);

      const { source, problem } = modSource(entry);
      if (problem) return problem;
      const sourceKey = entry.source === 'nexus'
        ? 'nexus:' + source.domain + ':' + source.modId + ':' + source.fileId
        : 'bundled:' + source.path;
      if (sources.has(sourceKey)) return '同一个 Mod 被列了两次：' + originLabel(entry);
      sources.add(sourceKey);

      if (present(entry.sha256) && !parseBlobId(entry.sha256)) {
        return label + '：sha256 不是 64 位十六进制：' + JSON.stringify(entry.sha256);
      }
      if (entry.kind === 'native' && !present(entry.entry)) {
        return label + '：kind 是 native 时必须写 entry（要加载的 DLL 文件名）';
      }
      if (entry.kind === 'package' && present(entry.entry)) return label + '：kind 是 package 时不应有 entry';
      if (entry.kind === 'native') {
        const dll = entry.entry;
        if (dll === '' || dll.includes('/') || dll.includes('\\') || dll === '.' || dll === '..') {
          return label + '：entry 必须是 DLL 文件名，不能带路径：' + JSON.stringify(dll);
        }
      }
    }

    const targets = new Set();
    for (const entry of manifest.config) {
      const label = '配置 ' + JSON.stringify(entry.file);
      if (!isSafeRelativePath(entry.file)) {
        return label + '：file 必须是相对整合包根目录的路径，用正斜杠，不能包含 .. 或盘符';
      }
      if (!names.has(entry.mod.trim().toLowerCase())) {
        return label + '：mod 指向的 ' + JSON.stringify(entry.mod) + ' 不在清单里';
      }
      if (entry.target === '' || entry.target.includes('/') || entry.target.includes('\\') || entry.target === '.' || entry.target === '..') {
        return label + '：target 只能是 Mod 目录里的一个文件名：' + JSON.stringify(entry.target);
      }
      const targetKey = entry.mod.trim().toLowerCase() + '/' + entry.target;
      if (targets.has(targetKey)) return label + '：同一个 Mod 的同一个 target 被配置了两次';
      targets.add(targetKey);
    }
    return null;
  }

  /** 分享码负载的形状检查：serde 解析不过的地方（缺字段、未知字段、类型不对）都算“不是合法的清单”。 */
  function shapeProblem(payload) {
    const isObject = (value) => value !== null && typeof value === 'object' && !Array.isArray(value);
    const within = (value, allowed) => Object.keys(value).every((key) => allowed.includes(key));
    const isText = (value) => typeof value === 'string';
    const isOptionalText = (value) => value == null || isText(value);
    // u64；原型只接受能精确表示的整数。
    const isUint = (value) => Number.isSafeInteger(value) && value >= 0;
    if (!isObject(payload) || !isUint(payload.v) || !isObject(payload.manifest)) return '顶层';
    const manifest = payload.manifest;
    if (!within(manifest, ['pack', 'mods', 'config']) || !isObject(manifest.pack)) return '清单';
    if (manifest.mods !== undefined && !Array.isArray(manifest.mods)) return 'mods';
    if (manifest.config !== undefined && !Array.isArray(manifest.config)) return 'config';

    const pack = manifest.pack;
    if (!within(pack, ['schema', 'id', 'name', 'version', 'game', 'game_version', 'me3_version', 'description', 'author'])) return 'pack';
    if (!isText(pack.id) || packIdProblem(pack.id)) return 'pack.id';
    if (!isText(pack.name) || !isText(pack.version) || !isText(pack.game_version) || !isText(pack.me3_version)) return 'pack 字段';
    if (pack.schema !== undefined && !isUint(pack.schema)) return 'schema';
    if (pack.game !== undefined && pack.game !== GAME_ID) return 'game';
    if (!isOptionalText(pack.description) || !isOptionalText(pack.author)) return 'pack 可选字段';

    for (const entry of manifest.mods || []) {
      if (!isObject(entry)) return 'mod';
      const allowed = ['name', 'source', 'kind', 'enabled', 'version', 'sha256', 'domain', 'mod_id', 'file_id', 'path', 'entry'];
      if (!within(entry, allowed)) return 'mod';
      if (!isText(entry.name) || !['nexus', 'bundled'].includes(entry.source) || !['native', 'package'].includes(entry.kind)) return 'mod 字段';
      if (entry.enabled !== undefined && typeof entry.enabled !== 'boolean') return 'enabled';
      if (![entry.version, entry.sha256, entry.domain, entry.path, entry.entry].every(isOptionalText)) return 'mod 可选字段';
      if (entry.mod_id != null && !isUint(entry.mod_id)) return 'mod_id';
      if (entry.file_id != null && !isUint(entry.file_id)) return 'file_id';
    }
    for (const entry of manifest.config || []) {
      if (!isObject(entry) || !within(entry, ['file', 'mod', 'target'])) return 'config 项';
      if (!isText(entry.file) || !isText(entry.mod) || !isText(entry.target)) return 'config 项';
    }
    return null;
  }

  /** 补上 serde 的默认值：schema、game、enabled、mods、config。 */
  function withDefaults(manifest) {
    return {
      ...manifest,
      pack: { schema: MANIFEST_SCHEMA, game: GAME_ID, ...manifest.pack },
      mods: (manifest.mods || []).map((entry) => ({ enabled: true, ...entry })),
      config: manifest.config || [],
    };
  }


  return {encodeShareCode,decodeShareCode,digest:async text=>toHex(await sha256(encoder.encode(text)))};
}
