/* 夜渡界面原型：示例数据 + 与 crates/domain 一致的规则。
 *
 * 原型没有后端：分享码用浏览器自带的 CompressionStream（deflate-raw）和 Web Crypto（SHA-256）
 * 真正生成，规则照抄 crates/domain/src/{ids,save,library,manifest,verify,plan,share}.rs，
 * 所以这里看到的结果与 Rust 侧一致。数据都是示例：哈希来自 .scratch/hashes.cjs，
 * N 网条目编号是占位值；不联网、不写盘。
 */
(() => {
  'use strict';

  /* ---------- 常量（与 crates/domain/src 一致） ---------- */

  const SHARE_PREFIX = 'NF1.';
  const PAYLOAD_VERSION = 1;
  const MAX_INFLATED = 4 * 1024 * 1024;
  const MANIFEST_SCHEMA = 1;
  const GAME_ID = 'nightreign';
  const NEXUS_DOMAIN = 'eldenringnightreign';
  const VANILLA_SAVE = 'NR0000.sl2';
  const MAX_SAVE_SEQUENCE = 99;
  const MAX_NAME_LENGTH = 80;

  /* ---------- DOM ---------- */

  const $ = (selector, root = document) => root.querySelector(selector);
  const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];

  const SVG_NS = 'http://www.w3.org/2000/svg';
  const SVG_TAGS = new Set(['svg', 'circle']);
  const DOM_PROPERTIES = new Set(['value', 'checked', 'disabled', 'hidden', 'selected', 'open', 'indeterminate']);

  /** 构造元素。class、data-*、aria-* 等走 setAttribute；on* 是事件；
   *  value、checked、disabled 等走 DOM 属性（要等子节点挂上去才生效）。
   *  字符串一律作为文本节点插入——粘贴进来的分享码永远不会被当成 HTML。 */
  function el(tag, props, ...children) {
    const node = SVG_TAGS.has(tag) ? document.createElementNS(SVG_NS, tag) : document.createElement(tag);
    const deferred = [];
    for (const [key, value] of Object.entries(props || {})) {
      if (value == null || value === false) continue;
      if (key.startsWith('on') && typeof value === 'function') node.addEventListener(key.slice(2), value);
      else if (DOM_PROPERTIES.has(key)) deferred.push([key, value]);
      else node.setAttribute(key, value === true ? '' : String(value));
    }
    const nodes = children.flat(Infinity).filter((child) => child != null && child !== false);
    if (nodes.length) node.append(...nodes);
    for (const [key, value] of deferred) node[key] = value;
    return node;
  }

  function fill(node, ...children) {
    const nodes = children.flat(Infinity).filter((child) => child != null && child !== false);
    node.replaceChildren(...nodes);
    return node;
  }

  const tag = (tone, text) => el('span', { class: 'tag', 'data-tone': tone }, text);
  const cell = (label, ...children) => el('td', { 'data-label': label }, ...children);

  /* ---------- 字节、哈希、分享码 ---------- */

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
    Prefix: '这不是夜渡的分享码：应以 ' + SHARE_PREFIX + ' 开头',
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

  /* ---------- 领域规则（照抄 crates/domain/src） ---------- */

  // 整串匹配：JS 的 $ 会放过结尾的换行，这里要求后面什么都没有。
  const exact = (source) => new RegExp('^(?:' + source + ')(?![^])');
  const SAVE_NAME = exact('NR[A-Z0-9-]{3,19}\\.sl2');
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

  /** ids::PackId::fingerprint：sha256 的前 3 字节，大写十六进制。 */
  async function packFingerprint(id) {
    return toHex((await sha256(encoder.encode(id))).subarray(0, 3)).toUpperCase();
  }

  /** save::SaveName::parse */
  function parseSaveName(value) {
    return typeof value === 'string' && SAVE_NAME.test(value) ? { name: value, vanilla: value === VANILLA_SAVE } : null;
  }

  /** save::SaveName::generate */
  function generateSaveName(fingerprint, sequence) {
    if (!Number.isInteger(sequence) || sequence < 1 || sequence > MAX_SAVE_SEQUENCE) {
      throw new RangeError('存档序号必须在 1 到 ' + MAX_SAVE_SEQUENCE + ' 之间：' + sequence);
    }
    return 'NRP' + fingerprint + '-' + String(sequence).padStart(2, '0') + '.sl2';
  }

  /** save::scan_saves：只认合法文件名，合并 .bak 伴随文件，原版排第一，其余按文件名排序。
   *  pending 是原型自己的标记：文件要等 me3 首次启动时才从底本复制出来。 */
  function scanSaves(facts) {
    const slots = [];
    for (const fact of facts) {
      const name = parseSaveName(fact.fileName);
      if (name) {
        slots.push({
          name: name.name,
          vanilla: name.vanilla,
          sizeBytes: fact.sizeBytes,
          modifiedMs: fact.modifiedMs,
          hasBackup: false,
          pending: fact.pending === true,
        });
      }
    }
    for (const fact of facts) {
      if (!fact.fileName.endsWith('.bak')) continue;
      const slot = slots.find((candidate) => candidate.name === fact.fileName.slice(0, -4));
      if (slot) slot.hasBackup = true;
    }
    slots.sort((a, b) => Number(b.vanilla) - Number(a.vanilla) || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    return slots;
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

  /** 表格里用的短来源说明；完整说明见 originLabel。 */
  function originShort(entry) {
    const { source, problem } = modSource(entry);
    if (problem) return originLabel(entry);
    return entry.source === 'nexus' ? 'Mod ' + source.modId + ' · 文件 ' + source.fileId : source.path;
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

  /** verify::verify_pack。返回 { readiness, issues }，issue 的 code、severity、message、hint 与后端一致。 */
  function verifyPack(manifest, input) {
    const issues = [];
    const want = manifest.pack;
    const add = (code, severity, subject, message, hint) => issues.push({ code, severity, subject, message, hint });

    if (!input.gameInstalled) {
      add('game-missing', 'blocker', null, '没有找到《黑夜君临》的安装目录', '在 Steam 里安装游戏后再试');
    } else if (input.gameVersion == null) {
      add('game-version-unknown', 'warning', null, '读不到游戏版本，无法与清单核对', '仍可出发；游戏更新后建议重新校验');
    } else if (input.gameVersion !== want.game_version) {
      add('game-version-mismatch', 'blocker', null,
        '游戏版本是 ' + input.gameVersion + '，清单要求 ' + want.game_version, '更新游戏，或让分享方按当前版本重新导出');
    }

    if (!input.me3Installed) {
      add('me3-missing', 'blocker', null, '没有找到 me3', '安装 me3 后再试');
    } else if (input.me3Version == null) {
      add('me3-version-unknown', 'warning', null, '读不到 me3 版本，无法与清单核对', '仍可出发；me3 更新后建议重新校验');
    } else if (input.me3Version !== want.me3_version) {
      add('me3-version-mismatch', 'blocker', null,
        'me3 版本是 ' + input.me3Version + '，清单要求 ' + want.me3_version, '更新 me3，或让分享方按当前版本重新导出');
    }

    if (input.boundSave == null) {
      add('save-unbound', 'blocker', null, '整合包没有绑定存档', '带 Mod 进入游戏会写进原版存档；先为它新建一个存档');
    } else if (input.boundSave === VANILLA_SAVE) {
      add('save-vanilla', 'blocker', input.boundSave, '整合包绑定的是原版存档', '原版存档只读；请改绑一个 Mod 存档');
    }

    if (input.gameRunning) add('game-running', 'blocker', null, '游戏正在运行', '退出游戏后再出发');

    const enabled = manifest.mods.filter((entry) => entry.enabled);
    if (enabled.length === 0) add('no-mods', 'warning', null, '没有启用任何 Mod', '这次出击等同于原版');
    for (const entry of enabled) {
      const declared = present(entry.sha256);
      const id = declared ? parseBlobId(entry.sha256) : null;
      if (declared && !id) {
        add('mod-invalid', 'blocker', entry.name, '清单里的来源或哈希有误', '重新导出这份整合包');
      } else if (!declared) {
        add('mod-unverified', 'warning', entry.name, '清单没有声明哈希，无法核对', '可以出发，但无法保证与分享方的文件一致');
      } else if (!input.library.has(id)) {
        add('mod-missing', 'blocker', entry.name,
          '本地库里没有这个 Mod（哈希 ' + id.slice(0, 12) + '…）', '到“分享与安装”里补齐');
      }
    }

    const readiness = issues.some((issue) => issue.severity === 'blocker') ? 'blocked'
      : issues.some((issue) => issue.severity === 'warning') ? 'attention' : 'ready';
    return { readiness, issues };
  }

  /** plan::plan_install。只看启用的 Mod；item.detail 与 blockers 的文本与后端一致。 */
  function planInstall(manifest, library, mode) {
    const items = [];
    const blockers = [];
    let needsBundle = manifest.config.length > 0;

    for (const entry of manifest.mods.filter((mod) => mod.enabled)) {
      const declared = present(entry.sha256);
      const id = declared ? parseBlobId(entry.sha256) : null;
      let action;
      let detail;
      if (entry.source === 'bundled') {
        needsBundle = true;
        action = 'bundled';
        detail = '随包文件不在分享码里，需要另外拿到整合包文件夹或 zip';
      } else if (declared && !id) {
        action = 'unverified';
        detail = '清单里的来源或哈希有误';
      } else if (!declared) {
        action = 'unverified';
        detail = '清单没有声明哈希，下载后只记录、不校验';
      } else if (library.has(id)) {
        action = 'present';
        detail = '本地库已有，哈希一致';
      } else if (mode === 'premium') {
        action = 'download';
        detail = '经 N 网 API 自动下载并校验哈希';
      } else {
        action = 'manual';
        detail = '在浏览器里打开文件页下载，由本程序接管并校验哈希';
      }
      items.push({ name: entry.name, action, detail, entry });
    }

    if (needsBundle) {
      blockers.push('这份整合包带有随包文件（Mod 或配置），而分享码不含文件；请让对方导出整合包文件夹或 zip');
    }
    if (mode === 'offline' && items.some((item) => item.action === 'manual')) {
      blockers.push('没有 N 网 API key，无法核对文件是否仍然有效');
    }
    return { items, blockers };
  }

  /* ---------- 示例数据 ---------- */

  // sha256('nf-sample/<key>')，由 .scratch/hashes.cjs 算出（见 HANDOFF.md 第 5 节）。
  const SAMPLE_HASH = {
    'seamless-coop': '820c42f295c6749166c6880accd69b6df2b562c799006fc34b49264fdb5d28cd',
    'relic-hints': '69811f38bf05ec66589303dd848f72250e1035ee20ba0426509912fec789c7ff',
    'nightrain': 'f80b54d4d590794c62a469009a30888cca486b367096f39f40b04f03f59bfb99',
    'ground-contrast': '8fc2de4c3f3dc23887be9f527616e421d12347ac35a731eee07d5d4ab3b774bf',
    'loot-glow': '59103516c15043ef248e6a73f8812d8fe096ffe1751913ff472ddf96a588f397',
    'fps-unlock': '5aae70cf23eb530afb3fe335571b1b73995c896028c1733b34f87f7ddb366083',
    'ui-scale': '6d0dd713f4a79d005951af89bce1369161d3f3b5d6278cc0e21b4dbbaef3cdd6',
    'frametime': '48c01e890953f483832585690a3be5194530a8361f32dbb2eaf2bcb4f950b6a4',
    'reboss': 'e72e353174ad40949f03b668e734ac76ea36e34f9180baca5d7f460b8877674e',
    'practice': '5a7153230a1a96b523c78d0f2b72d63ca5e03b8fb979e66fe66e0199d272aacd',
  };

  // 同样来自 .scratch/hashes.cjs：启动时用来核对本文件的指纹算法与后端一致。
  const EXPECTED_FINGERPRINT = { 'with-friends': '8E761E', 'solo-prep': '621F0F', 'boss-practice': '4BB9A3' };

  // N 网条目：mod_id、file_id 和统计数字都是占位值，界面上已标明是示例。
  const CATALOG = [
    { key: 'seamless-coop', name: 'Seamless Co-op (Nightreign)', kind: 'native', entry: 'nrsc.dll', modId: 3, fileId: 12345, version: '1.13', downloads: 482310, updated: '2026-12-18', endorsements: 9120 },
    { key: 'relic-hints', name: '遗物提示', kind: 'package', modId: 41, fileId: 4101, version: '0.9', downloads: 96420, updated: '2026-12-20', endorsements: 2310 },
    { key: 'nightrain', name: '夜雨', kind: 'package', modId: 58, fileId: 5802, version: '2.0', downloads: 120845, updated: '2026-12-11', endorsements: 3480 },
    { key: 'ground-contrast', name: '地面对比度', kind: 'package', modId: 77, fileId: 7703, version: '1.2', downloads: 73310, updated: '2026-12-02', endorsements: 1875 },
    { key: 'loot-glow', name: '掉落物发光', kind: 'package', modId: 90, fileId: 9004, version: '1.4', downloads: 65500, updated: '2026-11-28', endorsements: 1640 },
    { key: 'fps-unlock', name: '帧率解锁', kind: 'native', entry: 'fpsunlock.dll', modId: 112, fileId: 11205, version: '1.0', downloads: 210400, updated: '2026-12-15', endorsements: 5210 },
    { key: 'ui-scale', name: '界面缩放', kind: 'native', entry: 'uiscale.dll', modId: 135, fileId: 13506, version: '0.7', downloads: 48990, updated: '2026-12-08', endorsements: 1190 },
    { key: 'frametime', name: '帧时间显示', kind: 'native', entry: 'frametime.dll', modId: 148, fileId: 14807, version: '1.1', downloads: 38220, updated: '2026-12-19', endorsements: 980 },
    { key: 'reboss', name: '再战 Boss', kind: 'native', entry: 'reboss.dll', modId: 160, fileId: 16008, version: '0.5', downloads: 29770, updated: '2026-12-22', endorsements: 860 },
    { key: 'practice', name: '练习模式', kind: 'package', modId: 173, fileId: 17309, version: '0.3', downloads: 24115, updated: '2026-12-23', endorsements: 705 },
  ];

  function catalogMod(key) {
    const item = CATALOG.find((entry) => entry.key === key);
    const entry = {
      name: item.name,
      source: 'nexus',
      kind: item.kind,
      enabled: true,
      version: item.version,
      sha256: SAMPLE_HASH[key],
      domain: NEXUS_DOMAIN,
      mod_id: item.modId,
      file_id: item.fileId,
    };
    if (item.entry) entry.entry = item.entry;
    return entry;
  }

  const PACK_DRAFTS = [
    {
      id: 'with-friends',
      name: '和好友联机',
      version: '1.2.0',
      description: '靠 Seamless Co-op 的好友邀请进房，不连官方服。',
      boundSave: 'NRP8E761E-01.sl2',
      mods: ['seamless-coop', 'nightrain', 'ground-contrast', 'loot-glow', 'ui-scale', 'frametime', 'fps-unlock'].map(catalogMod),
      config: [{ file: 'config/nrsc_settings.ini', mod: 'Seamless Co-op (Nightreign)', target: 'nrsc_settings.ini' }],
    },
    {
      id: 'solo-prep',
      name: '单人备战',
      version: '0.4.0',
      boundSave: 'NRP621F0F-01.sl2',
      mods: ['relic-hints', 'ground-contrast', 'loot-glow', 'ui-scale', 'frametime'].map(catalogMod),
      config: [],
    },
    {
      id: 'boss-practice',
      name: 'Boss 练习',
      version: '0.2.0',
      boundSave: 'NRP4BB9A3-01.sl2',
      mods: ['reboss', 'practice', 'fps-unlock'].map(catalogMod).concat([
        { name: '练习模式补丁（自研）', source: 'bundled', kind: 'package', enabled: true, path: 'mods/practice-patch/' },
      ]),
      config: [],
    },
  ];

  function buildManifest(draft) {
    const pack = {
      schema: MANIFEST_SCHEMA,
      id: draft.id,
      name: draft.name,
      version: draft.version,
      game: GAME_ID,
      game_version: '1.03.5',
      me3_version: '0.14.0',
    };
    if (draft.description) pack.description = draft.description;
    return { pack, mods: draft.mods, config: draft.config };
  }

  const now = Date.now();
  const hoursAgo = (hours) => now - hours * 3600 * 1000;

  const state = {
    route: 'launch',
    currentPackId: 'with-friends',
    packs: PACK_DRAFTS.map((draft) => ({
      id: draft.id,
      manifest: buildManifest(draft),
      fingerprint: '',
      boundSave: draft.boundSave || null,
    })),
    // 本地库按内容寻址。示例里故意缺 nightrain 和 practice 两个对象，好让校验和安装计划有东西可看。
    library: new Set(
      Object.entries(SAMPLE_HASH)
        .filter(([key]) => key !== 'nightrain' && key !== 'practice')
        .map(([, hash]) => hash),
    ),
    // 存档目录里的全部文件，包括 .bak 伴随文件和一个非存档文件。
    saveFiles: [
      { fileName: 'NR0000.sl2', sizeBytes: 5242880, modifiedMs: hoursAgo(5) },
      { fileName: 'NR0000.sl2.bak', sizeBytes: 5239808, modifiedMs: hoursAgo(6) },
      { fileName: 'NRP8E761E-01.sl2', sizeBytes: 5312640, modifiedMs: hoursAgo(5) },
      { fileName: 'NRP8E761E-01.sl2.bak', sizeBytes: 5308416, modifiedMs: hoursAgo(9) },
      { fileName: 'NRP621F0F-01.sl2', sizeBytes: 5287936, modifiedMs: hoursAgo(30) },
      { fileName: 'NRP621F0F-02.sl2', sizeBytes: 5283840, modifiedMs: hoursAgo(120) },
      { fileName: 'NRP4BB9A3-01.sl2', sizeBytes: 5269504, modifiedMs: hoursAgo(52) },
      { fileName: 'NRORPHAN.sl2.bak', sizeBytes: 1024, modifiedMs: hoursAgo(200) },
      { fileName: 'GraphicsConfig.ini', sizeBytes: 2048, modifiedMs: hoursAgo(300) },
    ],
    backups: [
      { id: 1, save: 'NRP8E761E-01.sl2', atMs: hoursAgo(48), sizeBytes: 5308416 },
    ],
    exportDrafts: {},
    env: { gameInstalled: true, gameVersion: '1.03.5', me3Installed: true, me3Version: '0.14.0', gameRunning: false },
    share: {
      sourcePackId: 'with-friends',
      code: '',
      pasted: '',
      mode: 'premium',
      manifest: null,
      plan: null,
      error: '',
      busy: false,
      progress: 0,
      bindSave: '',
      verified: null,
    },
    browse: { sort: 'hot' },
    logs: [
      {
        atMs: hoursAgo(5),
        packName: '和好友联机',
        profile: 'packs/with-friends/profile.me3',
        save: 'NRP8E761E-01.sl2',
        gameVersion: '1.03.5',
        me3Version: '0.14.0',
        mods: ['Seamless Co-op (Nightreign)', '夜雨', '地面对比度', '掉落物发光', '界面缩放', '帧时间显示', '帧率解锁'],
      },
      {
        atMs: hoursAgo(30),
        packName: '单人备战',
        profile: 'packs/solo-prep/profile.me3',
        save: 'NRP621F0F-01.sl2',
        gameVersion: '1.03.5',
        me3Version: '0.14.0',
        mods: ['遗物提示', '地面对比度', '掉落物发光', '界面缩放', '帧时间显示'],
      },
    ],
  };

  /* ---------- 派生数据 ---------- */

  const packById = (id) => state.packs.find((pack) => pack.id === id) || null;
  const currentPack = () => packById(state.currentPackId) || state.packs[0];
  const saveSlots = () => scanSaves(state.saveFiles);
  const packBoundTo = (saveName) => state.packs.find((pack) => pack.boundSave === saveName) || null;
  const enabledMods = (manifest) => manifest.mods.filter((entry) => entry.enabled);
  const exportDraft = (packId) => {
    if (!state.exportDrafts[packId]) state.exportDrafts[packId] = new Set();
    return state.exportDrafts[packId];
  };

  function verifyInput(boundSave) {
    return {
      gameInstalled: state.env.gameInstalled,
      gameVersion: state.env.gameVersion,
      me3Installed: state.env.me3Installed,
      me3Version: state.env.me3Version,
      library: state.library,
      boundSave: boundSave || null,
      gameRunning: state.env.gameRunning,
    };
  }

  /** 某个整合包的下一个存档序号；已经用到 99 返回 null。 */
  function nextSequence(pack) {
    const prefix = 'NRP' + pack.fingerprint + '-';
    let highest = 0;
    for (const slot of saveSlots()) {
      if (!slot.name.startsWith(prefix) || !slot.name.endsWith('.sl2')) continue;
      const digits = slot.name.slice(prefix.length, -4);
      if (!/^\d{2}$/.test(digits)) continue;
      highest = Math.max(highest, Number(digits));
    }
    return highest + 1 <= MAX_SAVE_SEQUENCE ? highest + 1 : null;
  }

  /* ---------- 格式化 ---------- */

  const pad2 = (value) => String(value).padStart(2, '0');

  function formatBytes(bytes) {
    if (bytes < 1024) return bytes + ' B';
    const units = ['KB', 'MB', 'GB'];
    let value = bytes / 1024;
    let unit = 0;
    while (value >= 1024 && unit < units.length - 1) {
      value /= 1024;
      unit += 1;
    }
    return value.toFixed(value >= 100 ? 0 : 1) + ' ' + units[unit];
  }

  function formatTime(ms) {
    const date = new Date(ms);
    return pad2(date.getMonth() + 1) + '-' + pad2(date.getDate()) + ' ' + pad2(date.getHours()) + ':' + pad2(date.getMinutes());
  }

  const formatCount = (value) => value.toLocaleString('zh-CN');

  /** 清单的 TOML 预览，字段顺序与 manifest.rs 的结构体一致。 */
  function toToml(manifest) {
    const quote = (text) => '"' + String(text).replace(/\\/g, '\\\\').replace(/"/g, '\\"').replace(/\n/g, '\\n') + '"';
    const pack = manifest.pack;
    const lines = [
      '[pack]',
      'schema = ' + pack.schema,
      'id = ' + quote(pack.id),
      'name = ' + quote(pack.name),
      'version = ' + quote(pack.version),
      'game = ' + quote(pack.game),
      'game_version = ' + quote(pack.game_version),
      'me3_version = ' + quote(pack.me3_version),
    ];
    if (present(pack.description)) lines.push('description = ' + quote(pack.description));
    if (present(pack.author)) lines.push('author = ' + quote(pack.author));
    if (manifest.mods.length === 0) lines.push('mods = []');
    for (const entry of manifest.mods) {
      lines.push('', '[[mods]]', 'name = ' + quote(entry.name), 'source = ' + quote(entry.source), 'kind = ' + quote(entry.kind));
      lines.push('enabled = ' + entry.enabled);
      if (present(entry.version)) lines.push('version = ' + quote(entry.version));
      if (present(entry.sha256)) lines.push('sha256 = ' + quote(entry.sha256));
      if (present(entry.domain)) lines.push('domain = ' + quote(entry.domain));
      if (present(entry.mod_id)) lines.push('mod_id = ' + entry.mod_id);
      if (present(entry.file_id)) lines.push('file_id = ' + entry.file_id);
      if (present(entry.path)) lines.push('path = ' + quote(entry.path));
      if (present(entry.entry)) lines.push('entry = ' + quote(entry.entry));
    }
    for (const entry of manifest.config) {
      lines.push('', '[[config]]', 'file = ' + quote(entry.file), 'mod = ' + quote(entry.mod), 'target = ' + quote(entry.target));
    }
    return lines.join('\n') + '\n';
  }

  /* ---------- 渲染 ---------- */

  const VIEWS = ['launch', 'saves', 'packs', 'share', 'browse', 'logs'];
  const VIEW_TITLES = { launch: '出发', saves: '存档', packs: '整合包', share: '分享与安装', browse: '浏览', logs: '记录' };
  const RENDERERS = { launch: renderLaunch, saves: renderSaves, packs: renderPacks, share: renderShare, browse: renderBrowse, logs: renderLogs };

  const sectionFor = (view) => $('section.view[data-view="' + view + '"]');
  const fact = (label, value) => el('div', null, el('dt', null, label), el('dd', null, value));
  const numCell = (label, text) => el('td', { class: 'num', 'data-label': label }, text);

  let flashTimer = 0;

  function flash(message) {
    const node = $('#flash');
    node.textContent = message;
    node.hidden = false;
    clearTimeout(flashTimer);
    flashTimer = setTimeout(() => { node.hidden = true; }, 12000);
  }

  /** 重画当前视图和状态栏；重画之后把焦点还给同一个 id 的控件。 */
  function render() {
    const active = document.activeElement;
    const activeId = active && active.id ? active.id : null;
    let selection = null;
    if (active && typeof active.selectionStart === 'number' && active.type !== 'checkbox' && active.type !== 'radio') {
      selection = [active.selectionStart, active.selectionEnd];
    }
    renderStatusbar();
    RENDERERS[state.route](sectionFor(state.route));
    if (!activeId) return;
    const again = document.getElementById(activeId);
    if (!again || again === document.activeElement) return;
    again.focus({ preventScroll: true });
    if (selection) {
      try {
        again.setSelectionRange(selection[0], selection[1]);
      } catch {
        // 有的控件不支持选区，忽略。
      }
    }
  }

  function renderStatusbar() {
    const pack = currentPack();
    const env = state.env;
    const item = (label, value) => el('span', null, el('b', null, label), ' ' + value);
    fill($('#statusbar'),
      el('div', { class: 'env' },
        item('游戏', env.gameVersion || '读不到版本'),
        item('me3', env.me3Version || '读不到版本'),
        item('本地库', state.library.size + ' 个对象'),
        item('游戏进程', env.gameRunning ? '运行中' : '未运行'),
        item('当前整合包', pack.manifest.pack.name + (pack.boundSave ? ' · ' + pack.boundSave : ' · 未绑定存档')),
      ),
      el('span', null, '界面原型 · 示例数据，不联网、不写盘'),
    );
  }

  /* ---------- 出发 ---------- */

  const READINESS_TEXT = { ready: '可以出发', attention: '可以出发，留意下面几项', blocked: '现在不能出发' };
  const SEVERITY_TEXT = { ok: '通过', warning: '留意', blocker: '拦截' };
  const RING_RADIUS = 52;
  const RING_LENGTH = 2 * Math.PI * RING_RADIUS;

  function readinessRing(readiness, passed, total) {
    const ratio = total === 0 ? 1 : passed / total;
    return el('div', { class: 'readiness', 'data-state': readiness },
      el('svg', { class: 'ring', viewBox: '0 0 120 120', 'aria-hidden': 'true' },
        el('circle', { class: 'track', cx: 60, cy: 60, r: RING_RADIUS }),
        el('circle', {
          class: 'value',
          cx: 60,
          cy: 60,
          r: RING_RADIUS,
          'stroke-dasharray': RING_LENGTH.toFixed(2),
          'stroke-dashoffset': (RING_LENGTH * (1 - ratio)).toFixed(2),
        }),
      ),
      el('p', { class: 'verdict' }, READINESS_TEXT[readiness]),
      el('p', { class: 'fraction' }, passed + ' / ' + total + ' 项通过'),
    );
  }

  /** 把 verify_pack 的结果摊成逐项清单：每个检查项要么通过，要么带着它对应的那条 issue。 */
  function buildChecks(manifest, input, issues) {
    const find = (...codes) => issues.find((issue) => codes.includes(issue.code));
    const want = manifest.pack;
    const row = (title, okText, issue) => ({
      title,
      severity: issue ? issue.severity : 'ok',
      text: issue ? issue.message : okText,
    });
    const rows = [
      row('游戏安装', '已找到安装目录', find('game-missing')),
      row('游戏版本', '与清单一致（' + want.game_version + '）', find('game-version-mismatch', 'game-version-unknown')),
      row('me3', '已安装', find('me3-missing')),
      row('me3 版本', '与清单一致（' + want.me3_version + '）', find('me3-version-mismatch', 'me3-version-unknown')),
      row('绑定存档', input.boundSave || '', find('save-unbound', 'save-vanilla')),
      row('游戏进程', '未运行', find('game-running')),
    ];
    // Mod 逐条列在“需要处理”里，这里只汇总成一行，避免把出发页撑得很长。
    const enabled = enabledMods(manifest);
    if (enabled.length === 0) {
      rows.push(row('Mod 文件', '', find('no-mods')));
      return rows;
    }
    const modIssues = issues.filter((issue) => issue.code.startsWith('mod-'));
    const count = (code) => modIssues.filter((issue) => issue.code === code).length;
    const worst = modIssues.find((issue) => issue.severity === 'blocker') || modIssues[0];
    const parts = [];
    if (count('mod-invalid') > 0) parts.push('清单里有 ' + count('mod-invalid') + ' 个来源或哈希有误');
    if (count('mod-missing') > 0) parts.push('本地库缺 ' + count('mod-missing') + ' 个');
    if (count('mod-unverified') > 0) parts.push(count('mod-unverified') + ' 个没有声明哈希，无法核对');
    const text = parts.length > 0 ? parts.join('，') : '本地库里有 ' + enabled.length + ' / ' + enabled.length + ' 个';
    rows.push({ title: 'Mod 文件', severity: worst ? worst.severity : 'ok', text });
    return rows;
  }

  function checksList(rows) {
    return el('ul', { class: 'checks' }, rows.map((row) =>
      el('li', { 'data-severity': row.severity },
        el('span', null, el('b', null, row.title), row.text ? ' ' + row.text : ''),
        el('span', { class: 'state' }, SEVERITY_TEXT[row.severity]))));
  }

  function issuesList(issues) {
    if (issues.length === 0) return el('p', { class: 'hint' }, '没有需要处理的事项。');
    return el('ul', { class: 'issues' }, issues.map((issue) =>
      el('li', { 'data-severity': issue.severity },
        issue.subject ? tag(issue.severity === 'blocker' ? 'bad' : 'warn', issue.subject) : null,
        el('b', null, issue.message),
        el('span', { class: 'hint' }, issue.hint))));
  }

  function segmented(name, legend, options, current, action) {
    return el('div', { class: 'field' },
      el('span', null, legend),
      el('div', { class: 'segmented', role: 'radiogroup', 'aria-label': legend },
        options.map(([value, label], index) =>
          el('label', null,
            el('input', { type: 'radio', id: name + '-' + index, name, value, 'data-change': action, checked: value === current }),
            label))));
  }

  function renderLaunch(section) {
    const pack = currentPack();
    const manifest = pack.manifest;
    const input = verifyInput(pack.boundSave);
    const { readiness, issues } = verifyPack(manifest, input);
    const rows = buildChecks(manifest, input, issues);
    const passed = rows.filter((row) => row.severity === 'ok').length;
    const blocked = readiness === 'blocked';
    const codes = issues.map((issue) => issue.code);

    const actions = [el('button', { class: 'ts-button', id: 'launch-go', 'data-action': 'launch-go', disabled: blocked }, '出发')];
    if (codes.includes('mod-missing')) actions.push(el('a', { class: 'ts-button quiet', href: '#share' }, '去补齐缺失的 Mod'));
    if (codes.includes('save-unbound') || codes.includes('save-vanilla')) {
      actions.push(el('button', { class: 'ts-button quiet', id: 'launch-new-save', 'data-action': 'open-new-save' }, '为它新建存档'));
    }
    actions.push(el('p', { class: 'hint' },
      'me3 launch -p packs/' + pack.id + '/profile.me3 · start_online = false'
      + (pack.boundSave ? ' · 存档 ' + pack.boundSave : '')));

    const modRows = enabledMods(manifest).map((entry) => {
      const id = present(entry.sha256) ? parseBlobId(entry.sha256) : null;
      const bits = [entry.kind + (entry.entry ? ' · ' + entry.entry : '')];
      if (entry.version) bits.push('v' + entry.version);
      bits.push(id ? id.slice(0, 12) + '…' : '未声明哈希');
      if (!id) bits.push('无法核对');
      else if (!state.library.has(id)) bits.push('本地库没有');
      return el('li', null,
        el('span', { class: 'mod-name' }, entry.name),
        entry.source === 'bundled' ? tag('ok', '随包') : tag('mod', 'N 网'),
        el('span', { class: 'detail' }, bits.join(' · ')));
    });

    fill(section,
      el('div', { class: 'ts-worktop' },
        el('h1', { class: 'title' }, manifest.pack.name),
        el('div', { class: 'scope' },
          tag('mod', 'Mod 环境'),
          pack.boundSave
            ? tag(pack.boundSave === VANILLA_SAVE ? 'bad' : 'ok', '存档 ' + pack.boundSave)
            : tag('bad', '未绑定存档')),
        el('div', { class: 'tools' },
          el('label', { class: 'field' },
            el('span', null, '整合包'),
            el('select', { id: 'launch-pack', 'data-change': 'launch-pack', value: pack.id },
              state.packs.map((candidate) => el('option', { value: candidate.id }, candidate.manifest.pack.name)))),
          el('div', { class: 'demo' },
            el('span', { class: 'hint' }, '演示开关'),
            el('label', { class: 'switch' },
              el('input', { type: 'checkbox', id: 'demo-running', 'data-change': 'demo-running', checked: state.env.gameRunning }),
              '游戏运行中'),
            segmented('demo-game-version', '游戏版本',
              [['1.03.5', '1.03.5'], ['1.04.0', '1.04.0'], ['', '读不到']], state.env.gameVersion || '', 'demo-game-version'),
            segmented('demo-me3-version', 'me3 版本',
              [['0.14.0', '0.14.0'], ['0.13.0', '0.13.0'], ['', '读不到']], state.env.me3Version || '', 'demo-me3-version'))),
        el('div', { class: 'work' }, readinessRing(readiness, passed, rows.length), checksList(rows)),
        el('div', { class: 'actions' }, actions),
      ),
      el('aside', null,
        el('section', { class: 'panel' },
          el('h2', null, '这次带什么'),
          el('p', { class: 'hint' },
            '数组顺序就是加载顺序：' + modRows.length + ' 个启用，' + (manifest.mods.length - modRows.length) + ' 个停用。'),
          el('ul', { class: 'plan' }, modRows)),
        el('section', { class: 'panel' },
          el('h2', null, '环境'),
          el('dl', { class: 'facts' },
            fact('游戏', state.env.gameVersion || '读不到版本'),
            fact('me3', state.env.me3Version || '读不到版本'),
            fact('绑定存档', pack.boundSave || '未绑定'),
            fact('本地库', state.library.size + ' 个对象'),
            fact('存档目录', '%APPDATA%\\Nightreign\\<SteamID>\\'))),
        el('section', { class: 'panel' }, el('h2', null, '需要处理'), issuesList(issues))),
    );
  }

  /* ---------- 存档 ---------- */

  function renderSaves(section) {
    const locked = state.env.gameRunning;
    const slots = saveSlots();

    const rows = slots.map((slot) => {
      const owner = packBoundTo(slot.name);
      const bind = slot.vanilla
        ? tag('vanilla', '原版 · 不绑定')
        : el('select', {
          id: 'save-bind-' + slot.name.replace('.sl2', ''),
          'data-change': 'save-bind',
          'data-save': slot.name,
          disabled: locked,
          'aria-label': '把 ' + slot.name + ' 绑定给哪个整合包',
          value: owner ? owner.id : '',
        },
          el('option', { value: '' }, '不绑定'),
          state.packs.map((pack) => el('option', { value: pack.id }, pack.manifest.pack.name)));
      const note = slot.vanilla ? '原版存档，只读'
        : slot.pending ? '待 me3 首次启动时从底本复制'
        : '文件名即身份';
      return el('tr', null,
        el('th', { scope: 'row', 'data-label': '文件名' },
          el('div', { class: 'cell-stack' },
            el('span', { class: 'mono' }, slot.name),
            el('small', null, note))),
        numCell('大小', formatBytes(slot.sizeBytes)),
        numCell('修改时间', slot.pending ? '—' : formatTime(slot.modifiedMs)),
        cell('绑定整合包', bind),
        cell('伴随 .bak', slot.hasBackup ? tag('ok', '有') : tag(null, '无')),
        cell('', el('div', { class: 'row-actions' },
          el('button', {
            class: 'ts-button quiet small', id: 'copy-' + slot.name.replace('.sl2', ''), 'data-action': 'copy-save', 'data-save': slot.name,
            disabled: locked,
          }, '复制为新副本'),
          el('button', {
            class: 'ts-button quiet small', 'data-action': 'backup-save', 'data-save': slot.name,
            disabled: locked || slot.pending,
          }, '备份'))));
    });

    const table = el('div', { class: 'table-wrap' },
      el('table', null,
        el('thead', null, el('tr', null,
          ['文件名', '大小', '修改时间', '绑定整合包', '伴随 .bak'].map((title) => el('th', { scope: 'col' }, title)),
          el('th', { scope: 'col' }, el('span', { class: 'sr-only' }, '操作')))),
        el('tbody', null, rows)));

    const backups = el('section', { class: 'panel' },
      el('h2', null, '备份'),
      el('p', { class: 'hint' }, '备份放在程序自己的数据目录，不进 Steam 云。'),
      state.backups.length === 0
        ? el('p', { class: 'hint' }, '还没有备份。')
        : el('ul', { class: 'plan' }, state.backups.map((backup) =>
          el('li', null,
            el('span', { class: 'mod-name' }, backup.save),
            tag(null, formatTime(backup.atMs)),
            el('span', { class: 'detail' },
              formatBytes(backup.sizeBytes) + (backup.save === VANILLA_SAVE ? ' · 原版存档只读，不能还原覆盖' : '')),
            el('div', { class: 'row-actions' },
              el('button', {
                class: 'ts-button quiet small', 'data-action': 'restore-backup', 'data-id': backup.id,
                disabled: locked || backup.save === VANILLA_SAVE,
              }, '还原'))))));

    fill(section,
      el('div', { class: 'page-head' },
        el('div', null,
          el('h1', null, '存档'),
          el('p', null, '存档目录是 %APPDATA%\\Nightreign\\<SteamID>\\，整个目录被 Steam 云同步。每个版本一个独立文件名，不做原地覆盖。')),
        el('div', { class: 'tools' },
          el('button', { class: 'ts-button', id: 'saves-new', 'data-action': 'open-new-save', disabled: locked }, '新建存档副本'))),
      locked
        ? el('p', { class: 'notice', 'data-tone': 'warn' }, el('b', null, '游戏正在运行'), '存档写操作已停用，退出游戏后再试。')
        : null,
      table,
      el('p', { class: 'hint' }, '按文件名识别存档：NR 开头、.sl2 结尾。目录里的其他文件（GraphicsConfig.ini）不列出，孤立的 .bak 也不列出。'),
      backups,
    );
  }

  /* ---------- 整合包 ---------- */

  function renderPacks(section) {
    const pack = currentPack();
    const manifest = pack.manifest;
    const draft = exportDraft(pack.id);
    const selected = manifest.mods.filter((entry, index) => entry.source === 'nexus' && draft.has(index)).length;

    const rows = manifest.mods.map((entry, index) => {
      const id = present(entry.sha256) ? parseBlobId(entry.sha256) : null;
      const moveButton = (direction, label) => el('button', {
        class: 'ts-button quiet small',
        id: 'pack-move-' + direction + '-' + index,
        'data-action': 'pack-move',
        'data-index': index,
        'data-dir': direction,
        disabled: direction < 0 ? index === 0 : index === manifest.mods.length - 1,
        'aria-label': label + ' ' + entry.name,
      }, direction < 0 ? '↑' : '↓');
      return el('tr', null,
        numCell('顺序', String(index + 1)),
        el('th', { scope: 'row', 'data-label': 'Mod' },
          el('div', { class: 'cell-stack' },
            el('span', { class: 'mod-name' }, entry.name),
            el('small', null, entry.kind + (entry.entry ? ' · ' + entry.entry : '')))),
        cell('来源',
          el('div', { class: 'cell-stack' },
            entry.source === 'bundled' ? tag('ok', '随包') : tag('mod', 'N 网'),
            el('small', null, originShort(entry)))),
        cell('版本', entry.version || '—'),
        cell('哈希',
          el('div', { class: 'cell-stack' },
            el('span', { class: 'mono' }, id ? id.slice(0, 12) + '…' : '未声明'),
            el('small', null, !id ? '出发前无法核对' : state.library.has(id) ? '本地库已有' : '本地库没有'))),
        cell('启用',
          el('label', { class: 'switch', style: 'white-space:nowrap' },
            el('input', {
              type: 'checkbox', id: 'pack-mod-' + index, 'data-change': 'toggle-mod', 'data-index': index, checked: entry.enabled,
            }),
            entry.enabled ? '启用' : '停用')),
        cell('', el('div', { class: 'row-actions' }, moveButton(-1, '上移'), moveButton(1, '下移'))));
    });

    const table = el('div', { class: 'table-wrap' },
      el('table', null,
        el('thead', null, el('tr', null,
          ['顺序', 'Mod', '来源', '版本', '哈希', '启用'].map((title) => el('th', { scope: 'col' }, title)),
          el('th', { scope: 'col' }, el('span', { class: 'sr-only' }, '调整加载顺序')))),
        el('tbody', null, rows)));

    const exportRows = manifest.mods.map((entry, index) => {
      const bundled = entry.source === 'bundled';
      return el('label', null,
        el('input', {
          type: 'checkbox', id: 'export-' + index, 'data-change': 'export-bundle', 'data-index': index,
          checked: bundled || draft.has(index), disabled: bundled,
        }),
        el('span', null, entry.name),
        bundled ? tag('ok', '随包') : tag('mod', '只记来源'),
        el('span', { class: 'why' }, bundled
          ? '已经在包里，随包附带。'
          : '他人 Mod 默认只记来源，不带文件；勾选表示你已获授权，导出时改成随包路径。'));
    });

    const referenced = state.packs.flatMap((candidate) => candidate.manifest.mods).filter((entry) => present(entry.sha256));

    fill(section,
      el('div', null,
        el('div', { class: 'page-head' },
          el('div', null,
            el('h1', null, '整合包'),
            el('p', null, '整合包就是一个文件夹：pack.toml、生成的 profile.me3、随包的 mods/ 和 config/。')),
          el('div', { class: 'tools' },
            el('label', { class: 'field' },
              el('span', null, '当前整合包'),
              el('select', { id: 'packs-select', 'data-change': 'packs-select', value: pack.id },
                state.packs.map((candidate) => el('option', { value: candidate.id }, candidate.manifest.pack.name)))))),
        table),
      el('aside', null,
        el('section', { class: 'panel' },
          el('h2', null, '清单 pack.toml'),
          el('label', { class: 'field' },
            el('span', null, '只读预览，字段顺序与后端一致'),
            el('textarea', { id: 'pack-toml', readonly: true, rows: 14 }, toToml(manifest)))),
        el('section', { class: 'panel' },
          el('h2', null, '导出为整合包'),
          el('p', { class: 'hint' }, '导出只生成清单和配置；随包文件由你另外打包。'),
          el('div', { class: 'export-list' }, exportRows),
          el('div', { class: 'row' },
            el('button', { class: 'ts-button', id: 'pack-export', 'data-action': 'pack-export' }, '导出为整合包'),
            el('span', { class: 'hint' }, '已选 ' + selected + ' 个 Mod 随包附带'))),
        el('section', { class: 'panel' },
          el('h2', null, '本地库'),
          el('dl', { class: 'facts' },
            fact('对象数', state.library.size + ' 个'),
            fact('被引用', referenced.length + ' 次'),
            fact('缺失', referenced.filter((entry) => !state.library.has(parseBlobId(entry.sha256))).length + ' 个')),
          el('p', { class: 'hint' }, '按内容寻址：同一个哈希在磁盘上只有一份，多个整合包共用同一个 Mod 不会重复拷贝。'))),
    );
  }

  /* ---------- 分享与安装 ---------- */

  const INSTALL_MODES = [['premium', 'Premium'], ['free', '免费账号'], ['offline', '无 API key']];
  const MODE_LABEL = { premium: 'Premium', free: '免费账号', offline: '无 API key' };
  const PLAN_TONE = { present: 'ok', download: 'mod', manual: 'warn', bundled: 'bad', unverified: 'warn' };
  const PLAN_LABEL = { present: '本地已有', download: '自动下载', manual: '手动下载', bundled: '缺随包文件', unverified: '无法校验' };

  function renderShare(section) {
    const share = state.share;
    const source = packById(share.sourcePackId) || state.packs[0];

    const planBlock = [];
    if (share.error) {
      planBlock.push(el('p', { class: 'notice', 'data-tone': 'bad' }, el('b', null, '无法解析'), share.error));
    }
    if (share.plan) {
      const todo = share.plan.items.filter((item) => item.action === 'download' || item.action === 'manual');
      planBlock.push(el('h3', null, '安装计划 · ' + MODE_LABEL[share.mode] + ' · 「' + share.manifest.pack.name + '」'));
      planBlock.push(el('ul', { class: 'plan', id: 'share-plan-items' }, share.plan.items.map((item) => {
        const entry = item.entry;
        const filePage = item.action === 'manual'
          ? 'https://www.nexusmods.com/' + entry.domain + '/mods/' + entry.mod_id + '?tab=files&file_id=' + entry.file_id
          : null;
        return el('li', null,
          el('span', { class: 'mod-name' }, item.name),
          tag(PLAN_TONE[item.action], PLAN_LABEL[item.action]),
          el('span', { class: 'detail' }, item.detail),
          filePage ? el('span', { class: 'detail mono', style: 'overflow-wrap:anywhere' }, '文件页：' + filePage) : null);
      })));
      if (share.plan.blockers.length > 0) {
        planBlock.push(el('ul', { class: 'issues', id: 'share-blockers' }, share.plan.blockers.map((text) =>
          el('li', { 'data-severity': 'blocker' }, el('b', null, text)))));
      }
      planBlock.push(el('div', { class: 'row' },
        el('button', {
          class: 'ts-button', id: 'share-install', 'data-action': 'share-install',
          disabled: share.busy || share.plan.blockers.length > 0 || todo.length === 0,
        }, share.busy ? '模拟安装中…' : '模拟安装'),
        el('span', { class: 'hint' }, share.plan.blockers.length > 0 ? '有阻碍，先解决再安装。'
          : todo.length > 0 ? '原型不下载文件：只把缺失的哈希放进本地库，用来演示安装后的校验。'
          : '没有需要下载的 Mod。')));
      if (share.busy || share.progress > 0) {
        const percent = Math.round(share.progress * 100);
        planBlock.push(el('div', {
          class: 'progress', role: 'progressbar', 'aria-label': '模拟安装进度',
          'aria-valuemin': 0, 'aria-valuemax': 100, 'aria-valuenow': percent,
        }, el('i', { style: '--value:' + percent + '%' })));
      }
    }
    if (share.verified) {
      const { readiness, issues } = share.verified;
      planBlock.push(el('h3', null, '安装后校验'));
      planBlock.push(el('p', { class: 'hint' }, '安装完成后按出发前的同一套规则再校验一遍。'));
      planBlock.push(el('label', { class: 'field' },
        el('span', null, '这份清单绑定的存档'),
        el('select', { id: 'share-bind', 'data-change': 'share-bind', value: share.bindSave },
          el('option', { value: '' }, '不绑定'),
          saveSlots().filter((slot) => !slot.vanilla).map((slot) => el('option', { value: slot.name }, slot.name)))));
      planBlock.push(el('p', { id: 'share-verdict' }, el('b', null, READINESS_TEXT[readiness])));
      planBlock.push(issuesList(issues));
    }

    fill(section,
      el('div', { class: 'page-head' },
        el('div', null,
          el('h1', null, '分享与安装'),
          el('p', null, '分享码是清单的压缩文本，可以直接粘贴到聊天窗口；随包文件不在里面。'))),
      el('div', { class: 'share-grid' },
        el('section', { class: 'panel' },
          el('h2', null, '生成分享码'),
          el('label', { class: 'field' },
            el('span', null, '整合包'),
            el('select', { id: 'share-source', 'data-change': 'share-source', value: source.id },
              state.packs.map((pack) => el('option', { value: pack.id }, pack.manifest.pack.name)))),
          el('div', { class: 'row' },
            el('button', { class: 'ts-button', id: 'share-encode', 'data-action': 'share-encode' }, '生成'),
            el('button', { class: 'ts-button quiet', id: 'share-copy', 'data-action': 'share-copy', disabled: !share.code }, '复制')),
          el('label', { class: 'field' },
            el('span', null, '分享码'),
            el('textarea', { id: 'share-out', readonly: true, rows: 6, placeholder: '点“生成”得到分享码' }, share.code)),
          el('p', { class: 'hint' }, 'NF1.<base64url(4 字节校验 + deflate(JSON))>'
            + (share.code ? ' · ' + share.code.length + ' 个字符' : ' · 清单里只有来源和哈希，没有文件'))),
        el('section', { class: 'panel' },
          el('h2', null, '粘贴分享码'),
          el('label', { class: 'field' },
            el('span', null, '分享码'),
            el('textarea', { id: 'share-in', rows: 6, placeholder: 'NF1.…', 'data-input': 'share-pasted', value: share.pasted })),
          segmented('share-mode', '安装方式', INSTALL_MODES, share.mode, 'share-mode'),
          el('div', { class: 'row' },
            el('button', { class: 'ts-button', id: 'share-decode', 'data-action': 'share-decode' }, '解析并生成安装计划'),
            el('button', { class: 'ts-button quiet', id: 'share-demo', 'data-action': 'share-demo' }, '填入缺文件的示例分享码')),
          el('div', { class: 'plan-wrap', id: 'share-plan' }, planBlock))),
    );
  }

  /* ---------- 浏览 ---------- */

  const BROWSE_SORTS = [['hot', '热门'], ['month', '月榜'], ['recent', '最近更新']];
  const monthly = (item) => Math.round(item.downloads * 0.2);

  function renderBrowse(section) {
    const sort = state.browse.sort;
    const pack = currentPack();
    const cards = CATALOG.map((item) => ({ item, mod: catalogMod(item.key) })).sort((a, b) => {
      if (sort === 'recent') return a.item.updated < b.item.updated ? 1 : a.item.updated > b.item.updated ? -1 : 0;
      const metric = sort === 'month' ? monthly : (item) => item.downloads;
      return metric(b.item) - metric(a.item);
    });

    fill(section,
      el('div', { class: 'page-head' },
        el('div', null,
          el('h1', null, '浏览'),
          el('p', null, 'N 网的热门榜、月榜和最近更新，本地缓存，遵守限流。')),
        el('div', { class: 'tools' }, segmented('browse-sort', '榜单', BROWSE_SORTS, sort, 'browse-sort'))),
      el('p', { class: 'notice', 'data-tone': 'warn' },
        el('b', null, '示例数据'),
        'N 网条目、编号和数字都是占位值，原型不联网。真实榜单要用你自己的 API key，遵守按小时和天的限流，429 时看 Retry-After。'),
      el('div', { class: 'browse' }, cards.map(({ item }) => {
        const inPack = pack.manifest.mods.some((entry) => entry.name === item.name);
        const initials = item.name.split(/[^A-Za-z0-9]+/).filter(Boolean).slice(0, 2).map((word) => word[0]).join('').toUpperCase()
          || item.name.slice(0, 1);
        return el('article', { class: 'mod-card' },
          el('div', { class: 'thumb', 'aria-hidden': 'true' }, initials),
          el('h3', null, item.name),
          el('div', { class: 'meta' },
            el('span', null, '下载 ' + formatCount(item.downloads)),
            el('span', null, '月下载 ' + formatCount(monthly(item)) + '（示例估算）'),
            el('span', null, '赞同 ' + formatCount(item.endorsements)),
            el('span', null, '更新 ' + item.updated.slice(5))),
          el('div', { class: 'row' },
            tag('mod', 'N 网 · Mod ' + item.modId),
            inPack
              ? tag('ok', '已在「' + pack.manifest.pack.name + '」')
              : el('button', { class: 'ts-button quiet small', 'data-action': 'browse-add', 'data-key': item.key }, '加入当前整合包')));
      })),
    );
  }

  /* ---------- 记录 ---------- */

  function renderLogs(section) {
    fill(section,
      el('div', { class: 'page-head' },
        el('div', null,
          el('h1', null, '记录'),
          el('p', null, '每次出发记录 profile、存档名和 Mod 列表，便于排错。'))),
      el('section', { class: 'panel' },
        state.logs.length === 0
          ? el('p', { class: 'hint' }, '还没有出发记录。')
          : state.logs.map((record) =>
            el('details', null,
              el('summary', null, formatTime(record.atMs) + ' · ' + record.packName + ' · ' + record.save),
              el('div', { class: 'record-detail' },
                el('p', null, 'profile：', el('code', null, record.profile)),
                el('p', null, '命令：', el('code', null, 'me3 launch -p ' + record.profile)),
                el('p', null, '游戏 ' + record.gameVersion + ' · me3 ' + record.me3Version + ' · start_online = false'),
                el('ul', null, record.mods.map((name) => el('li', null, name))))))),
    );
  }

  /* ---------- 动作 ---------- */

  function selectPack(id) {
    if (!packById(id)) return;
    state.currentPackId = id;
    render();
  }

  function launchGame() {
    const pack = currentPack();
    const { readiness } = verifyPack(pack.manifest, verifyInput(pack.boundSave));
    if (readiness === 'blocked') return;
    state.logs.unshift({
      atMs: Date.now(),
      packName: pack.manifest.pack.name,
      profile: 'packs/' + pack.id + '/profile.me3',
      save: pack.boundSave,
      gameVersion: state.env.gameVersion || '读不到',
      me3Version: state.env.me3Version || '读不到',
      mods: enabledMods(pack.manifest).map((entry) => entry.name),
    });
    state.env.gameRunning = true;
    flash('已出发（示例，没有真的启动游戏）：' + pack.manifest.pack.name + ' · ' + pack.boundSave
      + '。演示开关“游戏运行中”已打开，存档写操作随之停用。');
    render();
  }

  function backupSave(name) {
    if (state.env.gameRunning) return;
    const slot = saveSlots().find((candidate) => candidate.name === name);
    if (!slot || slot.pending) return;
    const nextId = state.backups.reduce((highest, backup) => Math.max(highest, backup.id), 0) + 1;
    state.backups.unshift({ id: nextId, save: name, atMs: Date.now(), sizeBytes: slot.sizeBytes });
    flash('已备份 ' + name + '（示例，没有写盘）。备份在程序自己的数据目录，不进 Steam 云。');
    render();
  }

  function restoreBackup(id) {
    if (state.env.gameRunning) return;
    const backup = state.backups.find((candidate) => candidate.id === id);
    if (!backup || backup.save === VANILLA_SAVE) return;
    const file = state.saveFiles.find((candidate) => candidate.fileName === backup.save);
    if (!file) return;
    file.sizeBytes = backup.sizeBytes;
    file.modifiedMs = Date.now();
    flash('已把 ' + backup.save + ' 还原到 ' + formatTime(backup.atMs) + ' 的备份（示例，没有写盘）。');
    render();
  }

  function bindSave(name, packId) {
    if (state.env.gameRunning || name === VANILLA_SAVE) return;
    const pack = packById(packId);
    const previousOwner = packBoundTo(name);
    const previousSave = pack ? pack.boundSave : null;
    for (const candidate of state.packs) {
      if (candidate.boundSave === name) candidate.boundSave = null;
    }
    if (pack) pack.boundSave = name;
    flash(pack
      ? '已把 ' + name + ' 绑定给「' + pack.manifest.pack.name + '」'
        + (previousOwner && previousOwner !== pack ? '；原先绑定它的「' + previousOwner.manifest.pack.name + '」变成未绑定' : '')
        + (previousSave && previousSave !== name ? '；「' + pack.manifest.pack.name + '」原先绑定的 ' + previousSave + ' 变成未绑定' : '') + '。'
      : '已解除 ' + name + ' 的绑定。');
    render();
  }

  function toggleMod(index, enabled) {
    const entry = currentPack().manifest.mods[index];
    if (!entry) return;
    entry.enabled = enabled;
    render();
  }

  function moveMod(index, direction) {
    const mods = currentPack().manifest.mods;
    const target = index + direction;
    if (target < 0 || target >= mods.length) return;
    const [entry] = mods.splice(index, 1);
    mods.splice(target, 0, entry);
    render();
  }

  function toggleExport(index, checked) {
    const draft = exportDraft(state.currentPackId);
    if (checked) draft.add(index);
    else draft.delete(index);
    render();
  }

  function exportPack() {
    const source = currentPack();
    const draft = exportDraft(source.id);
    const mods = source.manifest.mods.map((entry, index) => {
      if (entry.source !== 'nexus' || !draft.has(index)) return { ...entry };
      const bundled = {
        name: entry.name,
        source: 'bundled',
        kind: entry.kind,
        enabled: entry.enabled,
        path: 'mods/nexus-' + entry.mod_id + '-' + entry.file_id + '/',
      };
      if (present(entry.version)) bundled.version = entry.version;
      if (present(entry.sha256)) bundled.sha256 = entry.sha256;
      if (present(entry.entry)) bundled.entry = entry.entry;
      return bundled;
    });
    let id = (source.id + '-export').slice(0, 32);
    for (let n = 2; packById(id); n += 1) id = (source.id + '-export-' + n).slice(0, 32);
    const manifest = {
      pack: { ...source.manifest.pack, id, name: (source.manifest.pack.name + '（导出）').slice(0, MAX_NAME_LENGTH) },
      mods,
      config: source.manifest.config.map((entry) => ({ ...entry })),
    };
    const problem = validateManifest(manifest);
    if (problem) {
      flash('导出失败：' + problem);
      return;
    }
    const pack = { id, manifest, fingerprint: '', boundSave: null };
    state.packs.push(pack);
    state.currentPackId = id;
    packFingerprint(id).then((fingerprint) => {
      pack.fingerprint = fingerprint;
      render();
    }, () => {});
    flash('已导出「' + manifest.pack.name + '」（示例，没有写盘）。它还没有绑定存档：到“存档”里为它新建一个。');
    render();
  }

  async function encodeShare() {
    const share = state.share;
    const pack = packById(share.sourcePackId) || state.packs[0];
    try {
      share.code = await encodeShareCode(pack.manifest);
      flash('已生成「' + pack.manifest.pack.name + '」的分享码：' + share.code.length + ' 个字符。');
    } catch (error) {
      share.code = '';
      flash('生成失败：' + error.message);
    }
    render();
  }

  async function copyShareCode() {
    const code = state.share.code;
    if (!code) return;
    try {
      await navigator.clipboard.writeText(code);
      flash('分享码已复制。');
    } catch {
      const node = document.getElementById('share-out');
      node.focus();
      node.select();
      flash('这个环境不允许直接写剪贴板，已选中分享码，请手动复制。');
    }
  }

  async function decodeShare() {
    const share = state.share;
    if (share.busy) return;
    share.progress = 0;
    share.verified = null;
    try {
      share.manifest = await decodeShareCode(share.pasted);
      share.error = '';
      share.plan = planInstall(share.manifest, state.library, share.mode);
      flash('分享码解析成功：「' + share.manifest.pack.name + '」，' + share.plan.items.length + ' 个启用的 Mod。');
    } catch (error) {
      share.manifest = null;
      share.plan = null;
      share.error = error instanceof ShareError ? error.message : '解析失败：' + error.message;
    }
    render();
  }

  /** 演示用：一份只有 N 网来源、缺两个 Mod 的清单，方便把“计划 → 模拟安装 → 安装后校验”走一遍。 */
  async function fillDemoShare() {
    const manifest = {
      pack: {
        schema: MANIFEST_SCHEMA,
        id: 'missing-demo',
        name: '演示：缺两个 Mod',
        version: '0.1.0',
        game: GAME_ID,
        game_version: '1.03.5',
        me3_version: '0.14.0',
      },
      mods: [catalogMod('nightrain'), catalogMod('practice')],
      config: [],
    };
    try {
      state.share.pasted = await encodeShareCode(manifest);
    } catch (error) {
      flash('生成示例分享码失败：' + error.message);
      return;
    }
    await decodeShare();
  }

  /** 安装方式或本地库变了，就按同一份清单重算计划。 */
  function replan() {
    const share = state.share;
    if (!share.manifest) return;
    share.plan = planInstall(share.manifest, state.library, share.mode);
    if (share.verified) share.verified = verifyPack(share.manifest, verifyInput(share.bindSave));
    render();
  }

  function reverify() {
    const share = state.share;
    if (!share.manifest) return;
    share.verified = verifyPack(share.manifest, verifyInput(share.bindSave));
    render();
  }

  async function simulateInstall() {
    const share = state.share;
    if (!share.plan || share.busy || share.plan.blockers.length > 0) return;
    const todo = share.plan.items.filter((item) => item.action === 'download' || item.action === 'manual');
    if (todo.length === 0) return;
    share.busy = true;
    share.progress = 0;
    let added = 0;
    for (let at = 0; at < todo.length; at += 1) {
      share.progress = at / todo.length;
      render();
      await new Promise((resolve) => setTimeout(resolve, 260));
      const id = parseBlobId(todo[at].entry.sha256);
      if (id && !state.library.has(id)) {
        state.library.add(id);
        added += 1;
      }
    }
    share.progress = 1;
    share.plan = planInstall(share.manifest, state.library, share.mode);
    share.verified = verifyPack(share.manifest, verifyInput(share.bindSave));
    flash('模拟安装完成：本地库新增 ' + added + ' 个对象（原型没有下载任何文件）。下面是安装后的一致性校验。');
    render();
  }

  function addFromBrowse(key) {
    const item = CATALOG.find((entry) => entry.key === key);
    const pack = currentPack();
    if (!item || pack.manifest.mods.some((entry) => entry.name === item.name)) return;
    const entry = {
      name: item.name,
      source: 'nexus',
      kind: item.kind,
      enabled: true,
      version: item.version,
      domain: NEXUS_DOMAIN,
      mod_id: item.modId,
      file_id: item.fileId,
    };
    if (item.entry) entry.entry = item.entry;
    pack.manifest.mods.push(entry);
    flash('已把「' + item.name + '」加进「' + pack.manifest.pack.name + '」。文件还没下载，所以清单里没有哈希：出发前只会提示无法核对。');
    render();
  }

  const CLICK_ACTIONS = {
    'launch-go': launchGame,
    'open-new-save': () => openNewSave(),
    'copy-save': (target) => openNewSave({ base: target.dataset.save }),
    'backup-save': (target) => backupSave(target.dataset.save),
    'restore-backup': (target) => restoreBackup(Number(target.dataset.id)),
    'pack-move': (target) => moveMod(Number(target.dataset.index), Number(target.dataset.dir)),
    'pack-export': exportPack,
    'share-encode': encodeShare,
    'share-copy': copyShareCode,
    'share-decode': decodeShare,
    'share-demo': fillDemoShare,
    'share-install': simulateInstall,
    'browse-add': (target) => addFromBrowse(target.dataset.key),
  };

  const CHANGE_ACTIONS = {
    'launch-pack': (target) => selectPack(target.value),
    'packs-select': (target) => selectPack(target.value),
    'demo-running': (target) => {
      state.env.gameRunning = target.checked;
      render();
    },
    'demo-game-version': (target) => {
      state.env.gameVersion = target.value || null;
      render();
    },
    'demo-me3-version': (target) => {
      state.env.me3Version = target.value || null;
      render();
    },
    'toggle-mod': (target) => toggleMod(Number(target.dataset.index), target.checked),
    'export-bundle': (target) => toggleExport(Number(target.dataset.index), target.checked),
    'save-bind': (target) => bindSave(target.dataset.save, target.value),
    'share-source': (target) => {
      state.share.sourcePackId = target.value;
      render();
    },
    'share-mode': (target) => {
      state.share.mode = target.value;
      replan();
    },
    'share-bind': (target) => {
      state.share.bindSave = target.value;
      reverify();
    },
    'browse-sort': (target) => {
      state.browse.sort = target.value;
      render();
    },
  };

  const INPUT_ACTIONS = {
    'share-pasted': (target) => {
      state.share.pasted = target.value;
    },
  };

  /* ---------- 新建存档副本 ---------- */

  const dialog = $('#new-save');
  const newSaveBase = $('#new-save-base');
  const newSavePack = $('#new-save-pack');
  const newSaveName = $('#new-save-name');
  const newSaveCreate = $('#new-save-create');
  let dialogOpenerId = '';

  function openNewSave({ base } = {}) {
    const slots = saveSlots();
    if (state.env.gameRunning || slots.length === 0) return;
    fill(newSaveBase, slots.map((slot) => el('option', { value: slot.name }, slot.vanilla ? slot.name + '（原版）' : slot.name)));
    fill(newSavePack, state.packs.map((pack) => el('option', { value: pack.id }, pack.manifest.pack.name)));
    newSaveBase.value = slots.some((slot) => slot.name === base) ? base : VANILLA_SAVE;
    newSavePack.value = state.currentPackId;
    syncNewSaveName();
    const active = document.activeElement;
    dialogOpenerId = active && active.id ? active.id : '';
    dialog.showModal();
  }

  /** 新文件名由整合包标识的指纹和下一个序号生成，用户改不了。 */
  function syncNewSaveName() {
    const pack = packById(newSavePack.value);
    const sequence = pack && pack.fingerprint ? nextSequence(pack) : null;
    newSaveName.value = sequence ? generateSaveName(pack.fingerprint, sequence) : '';
    newSaveName.placeholder = sequence ? '' : '这个整合包的存档序号已用尽（最多 99 个）';
    newSaveCreate.disabled = !sequence;
  }

  function createSave(event) {
    event.preventDefault();
    const pack = packById(newSavePack.value);
    const sequence = pack && pack.fingerprint ? nextSequence(pack) : null;
    const base = saveSlots().find((slot) => slot.name === newSaveBase.value);
    if (state.env.gameRunning || !pack || !sequence || !base) return;
    const name = generateSaveName(pack.fingerprint, sequence);
    state.saveFiles.push({ fileName: name, sizeBytes: base.sizeBytes, modifiedMs: Date.now(), pending: true });
    const previous = pack.boundSave;
    pack.boundSave = name;
    dialog.close();
    flash('已新建 ' + name + '（底本 ' + base.name + '）并绑定给「' + pack.manifest.pack.name + '」'
      + (previous ? '；它原先绑定的 ' + previous + ' 保持不变' : '') + '。首次启动时由 me3 从底本复制。');
    render();
    const opener = dialogOpenerId ? document.getElementById(dialogOpenerId) : null;
    if (opener) opener.focus({ preventScroll: true });
  }

  /* ---------- 路由与启动 ---------- */

  const sections = $$('section.view[data-view]');
  const navLinks = $$('nav[data-ts-menu] a[href^="#"]:not(.brand)');

  function route() {
    const requested = location.hash.replace(/^#/, '');
    const view = VIEWS.includes(requested) ? requested : 'launch';
    state.route = view;
    for (const section of sections) section.hidden = section.dataset.view !== view;
    for (const link of navLinks) {
      if (link.getAttribute('href') === '#' + view) link.setAttribute('aria-current', 'page');
      else link.removeAttribute('aria-current');
    }
    document.title = '夜渡 · ' + VIEW_TITLES[view];
    $('#flash').hidden = true;
    render();
  }

  async function init() {
    for (const section of sections) {
      section.addEventListener('click', (event) => {
        const target = event.target.closest('[data-action]');
        if (!target || target.disabled) return;
        const action = CLICK_ACTIONS[target.dataset.action];
        if (action) action(target, event);
      });
      section.addEventListener('change', (event) => {
        const target = event.target.closest('[data-change]');
        if (!target) return;
        const action = CHANGE_ACTIONS[target.dataset.change];
        if (action) action(target, event);
      });
      section.addEventListener('input', (event) => {
        const target = event.target.closest('[data-input]');
        if (!target) return;
        const action = INPUT_ACTIONS[target.dataset.input];
        if (action) action(target, event);
      });
    }
    newSavePack.addEventListener('change', syncNewSaveName);
    $('#new-save-form').addEventListener('submit', createSave);
    $('#new-save-cancel').addEventListener('click', () => dialog.close());
    addEventListener('hashchange', route);
    route();

    try {
      for (const pack of state.packs) pack.fingerprint = await packFingerprint(pack.id);
    } catch (error) {
      flash('当前环境算不了 SHA-256（' + error.message + '）：分享码和新建存档名不可用。');
    }
    for (const pack of state.packs) {
      const expected = EXPECTED_FINGERPRINT[pack.id];
      if (expected && pack.fingerprint && pack.fingerprint !== expected) {
        console.warn('存档指纹与 HANDOFF.md 第 5 节不一致：' + pack.id + ' ' + pack.fingerprint + ' ≠ ' + expected);
      }
    }
    render();
  }

  init().catch((error) => {
    console.error(error);
    flash('初始化失败：' + error.message);
  });

})();
