// 冒充 Tauri 的 window.__TAURI__：在内存里按宿主的规则模拟命令，数据初值来自 data.js（真实宿主的输出）。
//
// 这份桩件只覆盖已经接好的命令；各条线把它复制到自己的桩件目录后，按需要补自己的命令。
// 调试钩子：
//   window.__nightferryCalls     界面发出的每条命令和入参
//   window.__nightferryListener  界面注册的监听器
//   window.__nightferryEmit(payload)   假装宿主发了一个事件
//   window.__nightferrySetRunning(bool) 假装游戏开始或停止运行
//   window.__nightferryMeterResult(example) 模拟宿主收到并保存一局统计
(function () {
  const data = window.__nightferryData;
  const calls = [];
  const clone = (value) => JSON.parse(JSON.stringify(value));
  const now = () => Date.now();
  const fail = (code, message) => {
    throw { code, message, hint: null };
  };
  const snapshot = clone(data.snapshot);
  // Windows 安装版的状态示例。浏览器不会执行 me3。
  snapshot.environment.me3.bundled = true;
  const loader = clone(snapshot.environment.me3);
  window.__nightferryLoaderIntact = intact => {
    snapshot.environment.me3 = intact ? clone(loader) : {
      bundled: true, installed: false, path: null, version: null,
    };
    window.__nightferryEmit({type: 'stateChanged', reason: 'environment'});
  };
  snapshot.environment.damageMeter = {
    available: true, enabled: false, providedPacks: [], disabledPacks: [],
  };
  const details = clone(data.details);
  let pendingPlan = null;
  let pendingPackId = null;
  let activeJob = null;
  let planSeq = 0;
  let jobSeq = 0;

  const packSummary = (packId) => snapshot.packs.find((pack) => pack.id === packId);
  const detail = (packId) => details[packId] || fail('pack-not-found', '没有这个整合包：' + packId);

  const nextName = (bindToPackId) => {
    const fingerprint = bindToPackId ? data.fingerprints[bindToPackId] : data.unboundFingerprint;
    const prefix = 'NRP' + fingerprint + '-';
    const highest = snapshot.saves
      .map((save) => save.fileName)
      .filter((name) => name.startsWith(prefix) && name.endsWith('.sl2'))
      .map((name) => Number.parseInt(name.slice(prefix.length, -4), 10))
      .filter((value) => Number.isInteger(value))
      .reduce((a, b) => Math.max(a, b), 0);
    return prefix + String(highest + 1).padStart(2, '0') + '.sl2';
  };

  // 一个存档只绑一个整合包，一个整合包只绑一个存档。
  const setBinding = (packId, fileName) => {
    for (const save of snapshot.saves) {
      if (save.boundPackId === packId || (fileName && save.fileName === fileName)) {
        save.boundPackId = null;
        save.boundPackName = null;
      }
    }
    const pack = packSummary(packId);
    pack.boundSave = fileName;
    details[packId].summary.boundSave = fileName;
    if (fileName) {
      const save = snapshot.saves.find((candidate) => candidate.fileName === fileName);
      save.boundPackId = packId;
      save.boundPackName = pack.name;
    }
  };

  const sortSaves = () => {
    snapshot.saves.sort(
      (a, b) => (b.role === 'vanilla') - (a.role === 'vanilla') || a.fileName.localeCompare(b.fileName),
    );
  };

  // 浏览页的占位示例数据：sample: true，界面上会明确标注“占位示例”。
  // 真实的 browse 命令由宿主走 N 网并缓存；这里只模拟返回形状供界面走查。
  const browseSamples = {
    trending: {
      kind: 'trending',
      items: [
        { modId: 10001, name: '占位示例：联机大厅增强', summary: '占位示例条目，不是 N 网的真实数据。', author: '示例作者', version: '1.0', downloads: 12345, endorsements: 678, updatedUnixMs: now() - 86400000, pictureUrl: null },
        { modId: 10002, name: '占位示例：界面缩放', summary: '占位示例条目，用于查看卡片版式。', author: '示例作者', version: '0.7', downloads: 9876, endorsements: 321, updatedUnixMs: now() - 172800000, pictureUrl: null },
        { modId: 10003, name: '占位示例：掉落提示', summary: '占位示例条目。', author: '示例作者', version: '1.4', downloads: 5678, endorsements: 123, updatedUnixMs: now() - 259200000, pictureUrl: null },
      ],
      fetchedUnixMs: now() - 1800000,
      source: 'cache',
      sample: true,
      note: 'N 网 v1 响应字段名按公开类型定义解析，尚未用真实 API key 实测。',
      hourlyRemaining: 499,
      dailyRemaining: 4999,
    },
    monthly: {
      kind: 'monthly',
      items: [
        { modId: 20001, name: '占位示例：本月活跃条目', summary: '占位示例条目，不是 N 网的真实数据。', author: '示例作者', version: '2.1', downloads: 23456, endorsements: 890, updatedUnixMs: now() - 43200000, pictureUrl: null },
        { modId: 20002, name: '占位示例：近一月更新', summary: '占位示例条目。', author: '示例作者', version: '1.2', downloads: 7654, endorsements: 210, updatedUnixMs: now() - 129600000, pictureUrl: null },
      ],
      fetchedUnixMs: now() - 3600000,
      source: 'cache',
      sample: true,
      note: '月榜：v1 没有月度热度榜单端点，这里用 updated.json?period=1m 的近一月更新列表前几个 Mod 近似（口径与字段未核实）。N 网 v1 响应字段名按公开类型定义解析，尚未用真实 API key 实测。',
      hourlyRemaining: 499,
      dailyRemaining: 4999,
    },
    latestUpdated: {
      kind: 'latestUpdated',
      items: [
        { modId: 30001, name: '占位示例：刚更新的 Mod', summary: '占位示例条目，不是 N 网的真实数据。', author: '示例作者', version: '1.0.1', downloads: 4321, endorsements: 87, updatedUnixMs: now() - 600000, pictureUrl: null },
        { modId: 30002, name: '占位示例：今日更新', summary: '占位示例条目。', author: '示例作者', version: '0.9', downloads: 3456, endorsements: 65, updatedUnixMs: now() - 3600000, pictureUrl: null },
      ],
      fetchedUnixMs: now() - 300000,
      source: 'network',
      sample: true,
      note: 'N 网 v1 响应字段名按公开类型定义解析，尚未用真实 API key 实测。',
      hourlyRemaining: 498,
      dailyRemaining: 4998,
    },
  };

  // 演示夹具只有一个 Steam 账号。战绩保留在本次演示页面的内存中。
  const matches = [];
  let nextMatch = 1;
  // 演示只模拟宿主完成入账后的通知，不调用手动录入命令。
  window.__nightferryMeterResult = ({ steamId, matchId, finishedUnixMs, result }) => {
    if (!snapshot.environment.damageMeter.enabled || steamId !== snapshot.environment.saveAccount?.steamId) {
      return false;
    }
    const id = 'meter-' + matchId;
    if (matches.some(record => record.matchId === id)) return false;
    matches.unshift({ matchId: id, source: 'damageMeter', finishedUnixMs, result: clone(result) });
    window.__nightferryEmit({ type: 'settlement', steamId, matchId: id });
    return true;
  };
  const matchMetric = (players, field) => {
    const sum = players.reduce((n, p) => n + (p[field] ?? 0), 0);
    const team = players.every(p => p[field] != null) ? sum : null;
    const shares = players.map(p => team ? Math.floor(p[field] * 1000 / team) : null);
    if (team) {
      const rest = 1000 - shares.reduce((a, b) => a + b, 0);
      players.map((p, i) => ({ i, rest: (p[field] * 1000) % team }))
        .sort((a, b) => b.rest - a.rest).slice(0, rest).forEach(({ i }) => shares[i]++);
    }
    return {sum, team, shares};
  };
  const matchHistory = (steamId, savedId = null) => {
    if (steamId !== snapshot.environment.saveAccount?.steamId) fail('save-account-changed', '请重新扫描存档');
    const stats = { victories: 0, defeats: 0, abandoned: 0, personalDamage: 0, recordedMatches: 0, bestDamage: null, personalDamageTaken: 0, recordedTakenMatches: 0, bestDamageTaken: null };
    const reports = matches.slice().sort((a, b) => b.finishedUnixMs - a.finishedUnixMs).map(record => {
      const { players, outcome } = record.result;
      stats[{ victory: 'victories', defeat: 'defeats', abandoned: 'abandoned' }[outcome]]++;
      const self = players[0].damage;
      if (self != null) {
        stats.personalDamage += self;
        stats.recordedMatches++;
        stats.bestDamage = Math.max(stats.bestDamage ?? 0, self);
      }
      const taken = players[0].damageTaken;
      if (taken != null) {
        stats.personalDamageTaken += taken;
        stats.recordedTakenMatches++;
        stats.bestDamageTaken = Math.max(stats.bestDamageTaken ?? 0, taken);
      }
      const out = matchMetric(players, 'damage');
      const incoming = matchMetric(players, 'damageTaken');
      return {
        record, recordedDamage: out.sum, teamDamage: out.team, sharesPermille: out.shares,
        recordedDamageTaken: incoming.sum, teamDamageTaken: incoming.team, takenSharesPermille: incoming.shares,
      };
    });
    return clone({ steamId, inboxDir: '演示页面不读取本地文件', matches: reports, stats, savedId });
  };
  // 仅供浏览器演示和回归检查。桌面端使用 Rust 扫描器，构建时不会打包桩件。
  let local = null;
  let localId = 0;
  const outfitNames = ['星夜披风', '晨雾斗篷'];
  const sharedFile = 'parts/cape.dcx';
  function refreshOverlaps(packId) {
    const { mods, summary } = detail(packId);
    summary.issues = summary.issues.filter(issue => issue.code !== 'mod-overlap');
    if (outfitNames.every(name => mods.some(mod => mod.name === name && mod.enabled))) {
      outfitNames.forEach((subject, i) => summary.issues.push({
        code: 'mod-overlap', severity: 'warning', subject, hint: '可以停用其中一个。',
        message: sharedFile + ' 与「' + outfitNames[1 - i] + '」重叠',
      }));
    }
    Object.assign(packSummary(packId), summary);
  }
  const localCommands = {
    scan_local_mods: ({ request }) => {
      const source = request.previousPackId ? packSummary(request.previousPackId).lastImport : request.paths[0];
      const outfits = source === '披风合集';
      const items = outfits ? outfitNames.map((name, i) => ({
        name, kind: 'package', entry: null, files: 3, bytes: i ? 5244103 : 4399011,
        origin: source, enabled: true, overlaps: [{ index: 1 - i, file: sharedFile }],
      })) : [
        { name: '星辉外观', kind: 'package', entry: null, files: 6, bytes: 24380012 },
        { name: '清晰图标', kind: 'package', entry: null, files: 2, bytes: 2207843 },
        { name: '地图标记', kind: 'native', entry: 'MapPins.dll', files: 2, bytes: 423112 },
      ].map(item => ({ ...item, origin: source, enabled: true, overlaps: [] }));
      const targets = snapshot.packs.map(pack => ({
        packId: pack.id,
        changes: items.map(item => {
          const mods = details[pack.id].mods;
          const exists = mods.some(m => m.name === item.name);
          const other = outfits && mods.find(m => m.enabled && outfitNames.includes(m.name) && m.name !== item.name);
          const conflicts = other ? [sharedFile + ' 与「' + other.name + '」重叠'] : [];
          return { replaces: exists ? item.name : null, identical: exists && !item.entry, blocked: null, conflicts };
        }),
      }));
      local = { scanId: request.scanId, name: outfits ? '披风合集' : '双人探险', packId: null,
        version: null, items, targets, warnings: ['预览使用示例文件，不读取本机目录。'] };
      return clone(local);
    },
    cancel_local_import: ({ request }) => {
      if (local?.scanId === request.scanId) local = null;
      return null;
    },
    install_local_mods: ({ request }) => {
      if (local?.scanId !== request.scanId) fail('expired', '请重新选择文件');
      const picked = request.indices.map(i => local.items[i]);
      if (picked.some(m => m.entry) && !request.trustNative) fail('local-trust', '请确认 DLL 来源');
      const packId = request.packId || 'local-demo-' + (++localId);
      if (!request.packId) {
        const summary = {
          id: packId, name: request.name, version: '1.0.0', description: null, modCount: 0,
          enabledCount: 0, missingCount: 0, boundSave: null, readiness: 'blocked', lastLaunchedUnixMs: null,
          issues: [{code:'save-unbound', severity:'blocker', subject:null, message:'整合包没有绑定存档', hint:null}],
        };
        data.fingerprints[packId] = 'F0000' + localId;
        snapshot.packs.push(summary);
        details[packId] = {summary, mods:[]};
      }
      const {summary, mods} = detail(packId);
      let added = 0, updated = 0;
      for (const item of picked) {
        if (mods.some(m => m.name === item.name)) {
          if (!request.confirmChanges) fail('local-confirm','请确认更新');
          updated++;
        } else {
          mods.push({...item, index: mods.length, origin:'本地导入', source:'bundled', state:'unverified', version:null, sha256:null});
          added++;
        }
      }
      summary.modCount = mods.length;
      summary.enabledCount = mods.filter(m => m.enabled).length;
      summary.lastImport = picked[0].origin;
      refreshOverlaps(packId);
      snapshot.activePackId = packId;
      local = null;
      window.__nightferryEmit({ type: 'stateChanged', reason: 'local-import' });
      return { packId, name: summary.name, added, updated, skipped: 0 };
    },
  };
  const commands = {
    ...localCommands,
    select_save_account: ({ request }) => {
      if (request.steamId && request.steamId !== snapshot.environment.saveAccount?.steamId) {
        fail('save-account-invalid', '演示页面只有一个账号');
      }
      return clone(snapshot);
    },
    match_history: ({ request }) => matchHistory(request.steamId),
    set_damage_meter: ({ request }) => {
      if (request.steamId !== snapshot.environment.saveAccount?.steamId) {
        fail('save-account-changed', '请重新扫描存档');
      }
      if (typeof request.enabled !== 'boolean') fail('meter-invalid', '请指定是否开启自动统计');
      snapshot.environment.damageMeter.enabled = request.enabled;
      return clone(snapshot);
    },
    save_match: ({ request }) => {
      matchHistory(request.steamId);
      const old = matches.find(r => r.matchId === request.matchId);
      if (request.matchId && !old) fail('match-not-found', '找不到这条战绩');
      const record = old || { matchId: 'manual-' + nextMatch++, source: 'manual' };
      record.finishedUnixMs = request.finishedUnixMs ?? record.finishedUnixMs ?? now();
      record.result = clone(request.result);
      if (!old) matches.unshift(record);
      return matchHistory(request.steamId, record.matchId);
    },
    delete_match: ({ request }) => {
      matchHistory(request.steamId);
      const index = matches.findIndex(r => r.matchId === request.matchId);
      if (index < 0) fail('match-not-found', '找不到这条战绩');
      matches.splice(index, 1);
      return matchHistory(request.steamId);
    },
    snapshot: () => clone(snapshot),
    activate_pack: ({ request }) => {
      detail(request.packId);
      snapshot.activePackId = request.packId;
      return null;
    },
    pack_detail: ({ request }) => clone(detail(request.packId)),
    set_mod_enabled: ({ request }) => {
      const mods = detail(request.packId).mods;
      mods[request.index].enabled = request.enabled;
      detail(request.packId).summary.enabledCount = mods.filter((row) => row.enabled).length;
      refreshOverlaps(request.packId);
      return clone(detail(request.packId));
    },
    move_mod: ({ request }) => {
      const mods = detail(request.packId).mods;
      const [row] = mods.splice(request.from, 1);
      mods.splice(request.to, 0, row);
      mods.forEach((row, index) => {
        row.index = index;
      });
      return clone(detail(request.packId));
    },
    next_save_name: ({ request }) => nextName(request.bindToPackId ?? null),
    create_save: ({ request }) => {
      const fileName = nextName(request.bindToPackId ?? null);
      snapshot.saves.push({
        fileName,
        role: 'modded',
        sizeBytes: 0,
        modifiedUnixMs: now(),
        hasBackupCompanion: false,
        boundPackId: null,
        boundPackName: null,
        writable: false,
        pending: true,
        tags: [],
      });
      if (request.bindToPackId) setBinding(request.bindToPackId, fileName);
      sortSaves();
      return clone(snapshot);
    },
    bind_save: ({ request }) => {
      setBinding(request.packId, request.saveFile ?? null);
      return clone(snapshot);
    },
    set_save_tags: ({ request }) => {
      const save = snapshot.saves.find((candidate) => candidate.fileName === request.fileName);
      if (!save) fail('save-not-found', '没有这个存档：' + request.fileName);
      save.tags = clone(request.tags);
      return clone(snapshot);
    },
    backup_save: ({ request }) => {
      snapshot.backups.unshift({
        id: String(now()) + '-' + request.fileName,
        saveFile: request.fileName,
        createdUnixMs: now(),
        sizeBytes: 4096,
      });
      return clone(snapshot);
    },
    restore_backup: () => {
      snapshot.backups.unshift({
        id: String(now()) + '-auto',
        saveFile: 'NRP8E761E-01.sl2',
        createdUnixMs: now(),
        sizeBytes: 4096,
      });
      return clone(snapshot);
    },
    launch: ({ request }) => {
      const pack = packSummary(request.packId) || fail('pack-not-found', '没有这个整合包');
      const record = {
        startedUnixMs: now(),
        packId: pack.id,
        packName: pack.name,
        saveFile: pack.boundSave,
        modNames: detail(pack.id).mods.filter((row) => row.enabled).map((row) => row.name),
        outcome: { state: 'running' },
        detail: null,
      };
      snapshot.recentLaunches.unshift(record);
      snapshot.activePackId = pack.id;
      window.__nightferrySetRunning(true);
      return clone(record);
    },
    share_code: ({ request }) => {
      const pack = packSummary(request.packId) || fail('pack-not-found', '没有这个整合包：' + request.packId);
      const code = 'NF1.HARNESS-' + pack.id + '-' + pack.version + '-' + pack.name.length;
      return { code, length: code.length };
    },
    plan_install: ({ request }) => {
      const code = (request.code || '').trim();
      if (!code.startsWith('NF1.')) fail('share-code', '这不是夜渡的分享码：应以 NF1. 开头');
      if (code.length < 12) fail('share-code', '分享码不完整或含有无法识别的字符');
      const pack = snapshot.packs.find((candidate) => code.includes(candidate.id)) || snapshot.packs[0];
      const mods = detail(pack.id).mods.filter((row) => row.enabled);
      const items = mods.map((row) => {
        if (row.source === 'bundled') {
          return { name: row.name, action: 'bundleMissing', detail: '随包文件不在分享码里，需要另外拿到整合包文件夹或 zip', sizeBytes: null };
        }
        if (row.state === 'ready') {
          return { name: row.name, action: 'present', detail: '本地库已有，哈希一致', sizeBytes: null };
        }
        if (row.state === 'unverified') {
          return { name: row.name, action: 'unverified', detail: '请让分享方补上文件的 SHA-256，再生成分享码', sizeBytes: null };
        }
        return { name: row.name, action: 'manualDownload', detail: '在浏览器中打开来源页，下载原文件后拖进窗口核对。', sizeBytes: null };
      });
      const blockers =
        mods.some((row) => row.source === 'bundled')
          ? [{
              code: 'plan-blocked',
              severity: 'blocker',
              subject: null,
              message: '这份整合包带有随包文件（Mod 或配置），而分享码不含文件；请让对方导出整合包文件夹或 zip',
              hint: null,
            }]
          : [];
      const nexus = snapshot.environment.nexus || {};
      const mode = !nexus.apiKeyPresent ? 'offline' : nexus.premium === true ? 'premium' : 'free';
      planSeq += 1;
      pendingPlan = { planId: 'plan-harness-' + planSeq, packId: pack.id, installed: true, canDownload: false, packName: pack.name, packVersion: pack.version, mode, items, blockers };
      pendingPackId = pack.id;
      return clone(pendingPlan);
    },
    start_install: ({ request }) => {
      if (!pendingPlan || pendingPlan.planId !== request.planId) {
        fail('plan-not-found', '没有这个安装计划：' + request.planId + '；请重新解析分享码');
      }
      if (pendingPlan.mode === 'offline') {
        fail('plan-offline', '没有 N 网 API key：由本程序接管下载需要 key；请在浏览器里下载后手动导入');
      }
      if (pendingPlan.blockers.length) fail('plan-blocked', '这份计划还不能开始：' + pendingPlan.blockers[0].message);
      jobSeq += 1;
      const jobId = 'job-harness-' + jobSeq;
      activeJob = { jobId, cancelled: false, timers: [] };
      const timers = activeJob.timers;
      const total = Math.max(1, pendingPlan.items.filter((item) => item.action === 'manualDownload' || item.action === 'unverified').length);
      const emit = (payload) => window.__nightferryEmit(payload);
      const steps = [
        [80, { type: 'jobProgress', jobId, phase: 'preparing', completed: 0, total, message: '准备安装「' + pendingPlan.packName + '」，共 ' + total + ' 项需要下载' }],
        [320, { type: 'jobProgress', jobId, phase: 'opening', completed: 0, total, message: '正在打开「缺少的 Mod」的文件页…' }],
        [560, { type: 'jobProgress', jobId, phase: 'waiting', completed: 0, total, message: '等待浏览器交回 nxm:// 下载链接…' }],
        [820, { type: 'nxmReceived', link: 'nxm://eldenringnightreign/mods/58/files/5802?key=harness&expires=9999999999' }],
        [1080, { type: 'jobProgress', jobId, phase: 'downloading', completed: 0, total, message: '已收到下载链接，开始下载并核对哈希…' }],
        [1400, { type: 'jobProgress', jobId, phase: 'installed', completed: total, total, message: '「缺少的 Mod」已进库并校验通过' }],
        [1650, { type: 'jobProgress', jobId, phase: 'verifying', completed: total, total, message: '全部完成，正在做一致性校验…' }],
      ];
      steps.forEach(([delay, event]) => {
        timers.push(setTimeout(() => {
          if (!activeJob || activeJob.jobId !== jobId || activeJob.cancelled) return;
          emit(event);
        }, delay));
      });
      timers.push(setTimeout(() => {
        if (!activeJob || activeJob.jobId !== jobId || activeJob.cancelled) return;
        emit({
          type: 'installVerified',
          jobId,
          report: {
            packId: pendingPackId,
            readiness: 'blocked',
            issues: [{
              code: 'save-unbound',
              severity: 'blocker',
              subject: null,
              message: '整合包没有绑定存档',
              hint: '带 Mod 进入游戏会写进原版存档；先为它新建一个存档',
            }],
          },
        });
      }, 1850));
      timers.push(setTimeout(() => {
        if (!activeJob || activeJob.jobId !== jobId || activeJob.cancelled) return;
        activeJob = null;
        emit({ type: 'jobFinished', jobId, ok: true, message: '安装完成，但一致性校验有 1 项拦截，暂不能出发' });
      }, 2050));
      return { jobId };
    },
    cancel_job: ({ request }) => {
      if (!activeJob || activeJob.jobId !== request.jobId) fail('job-not-found', '没有这个安装任务：' + request.jobId);
      activeJob.cancelled = true;
      activeJob.timers.forEach(clearTimeout);
      const jobId = activeJob.jobId;
      activeJob = null;
      setTimeout(() => window.__nightferryEmit({ type: 'jobFinished', jobId, ok: false, message: '安装已取消' }), 60);
      return null;
    },
    open_plan_pages: ({ request }) => {
      if (!pendingPlan || pendingPlan.planId !== request.planId) {
        fail('plan-not-found', '没有这个安装计划：' + request.planId + '；请重新解析分享码');
      }
      const count = pendingPlan.items.filter(
        (item) => item.action === 'manualDownload' || item.action === 'unverified',
      ).length;
      window.__nightferryOpenedPages = (window.__nightferryOpenedPages || 0) + count;
      return count;
    },
    import_files: ({ request }) => {
      if (!pendingPlan || pendingPlan.planId !== request.planId) {
        fail('plan-not-found', '没有这个安装计划：' + request.planId + '；请重新解析分享码');
      }
      const result = { imported: [], unmatched: [], failed: [], stillMissing: [] };
      const waiting = pendingPlan.items.filter((item) => item.action === 'manualDownload').map((item) => item.name);
      for (const path of request.paths || []) {
        const fileName = String(path).split(/[\\/]/).pop();
        // 约定：文件名里带 wrong 的当作哈希对不上清单的文件。
        if (/wrong/i.test(fileName)) {
          result.unmatched.push(fileName);
          continue;
        }
        const name = waiting.shift();
        if (!name) {
          result.unmatched.push(fileName);
          continue;
        }
        result.imported.push(name);
        const item = pendingPlan.items.find((candidate) => candidate.name === name);
        item.action = 'present';
        item.detail = '本地库已有，哈希一致';
        // 库变了：之后重新解析的计划里，这个 Mod 算“本地已有”。
        const row = detail(pendingPackId).mods.find((candidate) => candidate.name === name);
        if (row) row.state = 'ready';
      }
      result.stillMissing = waiting.slice();
      setTimeout(() => window.__nightferryEmit({ type: 'stateChanged', reason: 'install-imported' }), 0);
      return result;
    },
    set_nexus_key: ({ request }) => {
      const key = (request.apiKey || '').trim();
      snapshot.environment.nexus = snapshot.environment.nexus || {};
      snapshot.environment.nexus.apiKeyPresent = key.length > 0;
      // 壳在命令结束后会通知界面重新取快照。
      setTimeout(() => window.__nightferryEmit({ type: 'stateChanged', reason: 'nexus-key-changed' }), 0);
      return clone(snapshot);
    },
    browse_list: ({ request }) => {
      if (window.__nightferryBrowseNoKey) {
        fail('nexus-missing-key', '没有 N 网 API key');
      }
      const kind = request && request.kind ? request.kind : 'trending';
      const sample = browseSamples[kind];
      if (!sample) fail('browse-kind', '未知榜单：' + kind);
      const result = clone(sample);
      if (request && request.refresh) {
        result.source = 'network';
        result.fetchedUnixMs = now();
      }
      return result;
    },
    pack_manifest: ({ request }) => {
      const target = detail(request.packId);
      const summary = target.summary;
      const lines = [
        '[pack]',
        'schema = 1',
        'id = "' + summary.id + '"',
        'name = "' + summary.name + '"',
        'version = "' + summary.version + '"',
        'game = "nightreign"',
      ];
      for (const row of target.mods) {
        lines.push('', '[[mods]]', 'name = "' + row.name + '"', 'enabled = ' + row.enabled);
      }
      return lines.join('\n') + '\n';
    },
  };

  const listeners = [];
  window.__nightferryCalls = calls;
  window.__nightferryListeners = listeners;
  window.__nightferryListener = null;
  window.__nightferrySetRunning = (running) => {
    snapshot.environment.gameRunning = running;
    for (const save of snapshot.saves) {
      save.writable = !running && save.role !== 'vanilla' && !save.pending;
    }
  };
  window.__nightferryBrowseNoKey = false;
  window.__nightferrySetBrowseNoKey = (value) => {
    window.__nightferryBrowseNoKey = !!value;
  };
  // 假装用户在文件选择框里选了这些文件；null 表示取消。
  window.__nightferryPickFiles = null;
  window.__nightferryOpenedPages = 0;
  window.__nightferryListener = null;
  window.__nightferrySetRunning = (running) => {
    snapshot.environment.gameRunning = running;
    for (const save of snapshot.saves) {
      save.writable = !running && save.role !== 'vanilla' && !save.pending;
    }
  };
  window.__nightferryEmit = (payload) => {
    for (const listener of listeners) {
      try {
        listener.handler({ event: listener.name, id: 1, payload });
      } catch (error) {
        console.error(error);
      }
    }
  };
  window.__TAURI__ = {
    core: {
      invoke: async (command, args) => {
        const cloned = clone(args ?? {});
        calls.push({ command, args: cloned });
        const handler = commands[command] || fail('unknown-command', '未知命令：' + command);
        return handler(cloned);
      },
    },
    dialog: {
      open: async (options) => {
        calls.push({ command: 'dialog.open', args: clone(options ?? {}) });
        const picked = options?.directory ? ['披风合集'] : window.__nightferryPickFiles;
        if (!picked || picked.length === 0) return null;
        return options && options.multiple ? picked.slice() : picked[0];
      },
    },
    event: {
      listen: async (name, handler) => {
        const listener = { name, handler };
        listeners.push(listener);
        window.__nightferryListener = listener;
        return () => {
          const index = listeners.indexOf(listener);
          if (index >= 0) listeners.splice(index, 1);
        };
      },
    },
  };
})();
