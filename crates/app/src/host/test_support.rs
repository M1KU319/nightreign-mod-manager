//! 测试共用：临时目录、演示宿主、带“游戏运行中”开关的平台。

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use nightferry_contract::{AppEvent, PackSummary, Snapshot};
use nightferry_platform::{
    fixture::FixturePlatform, GameInstall, LaunchOptions, Me3Install, Platform, PlatformError,
    SaveAccount as PlatformSaveAccount,
};

use super::Host;
use crate::{
    library::{Library, MemoryLibrary},
    sample::{prepare_sample_saves, sample_library, sample_packs},
    sample_host,
};

/// 夹具外面再套一层：让测试能开关“游戏正在运行”。
struct FlagPlatform {
    inner: FixturePlatform,
    running: Arc<AtomicBool>,
    steam_id: Arc<Mutex<Option<String>>>,
}

impl Platform for FlagPlatform {
    fn name(&self) -> &'static str {
        self.inner.name()
    }

    fn app_data_dir(&self) -> Result<PathBuf, PlatformError> {
        self.inner.app_data_dir()
    }

    fn locate_game(&self) -> Result<Option<GameInstall>, PlatformError> {
        self.inner.locate_game()
    }

    fn game_version(&self, game: &GameInstall) -> Result<Option<String>, PlatformError> {
        self.inner.game_version(game)
    }

    fn save_accounts(&self) -> Result<Vec<PlatformSaveAccount>, PlatformError> {
        self.inner.save_accounts()
    }

    fn save_root(&self) -> Option<PathBuf> {
        self.inner.save_root()
    }

    fn active_steam_id(&self) -> Option<String> {
        self.steam_id.lock().unwrap().clone()
    }

    fn locate_me3(&self) -> Result<Option<Me3Install>, PlatformError> {
        self.inner.locate_me3()
    }

    fn is_game_running(&self) -> Result<bool, PlatformError> {
        Ok(self.running.load(Ordering::SeqCst))
    }

    fn me3_command(
        &self,
        me3: &Me3Install,
        profile: &Path,
        options: &LaunchOptions,
    ) -> Result<Command, PlatformError> {
        self.inner.me3_command(me3, profile, options)
    }

    fn register_url_scheme(&self, scheme: &str) -> Result<(), PlatformError> {
        self.inner.register_url_scheme(scheme)
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        self.inner.open_url(url)
    }
}

pub(crate) fn root_path(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("nightferry-app-{}-{label}", std::process::id()))
}

/// 每个测试用自己的目录；开头先清掉上一次运行留下的东西。
pub(crate) fn temp_root(label: &str) -> PathBuf {
    let root = root_path(label);
    let _ = fs::remove_dir_all(&root);
    root
}
pub(crate) fn host(label: &str) -> Host {
    sample_host(temp_root(label)).expect("演示宿主")
}

pub(crate) fn pack<'a>(snapshot: &'a Snapshot, id: &str) -> &'a PackSummary {
    snapshot.packs.iter().find(|pack| pack.id == id).expect("整合包")
}
pub(crate) fn save_dir(snapshot: &Snapshot) -> PathBuf {
    PathBuf::from(&snapshot.environment.save_account.as_ref().expect("存档账号").dir)
}
pub(crate) fn data_dir(snapshot: &Snapshot) -> PathBuf {
    PathBuf::from(&snapshot.environment.data_dir)
}

/// 带“游戏运行中”开关和事件记录的宿主。
pub(crate) fn watched_host(label: &str) -> (Host, Arc<AtomicBool>, Arc<Mutex<Vec<AppEvent>>>) {
    let root = temp_root(label);
    let fixture = FixturePlatform::new(root.clone()).expect("夹具");
    let bindings = prepare_sample_saves(&fixture).expect("示例存档");
    let running = Arc::new(AtomicBool::new(false));
    let platform = FlagPlatform {
        inner: fixture,
        running: running.clone(),
        steam_id: Arc::default(),
    };
    let mut host = Host::new(Box::new(platform), sample_packs(), memory_library(root), true);
    for (pack_id, name) in bindings {
        host.set_bound_save(&pack_id, Some(name)).expect("绑定");
    }
    let events = Arc::new(Mutex::new(Vec::new()));
    host.set_notifier({
        let events = events.clone();
        move |event| events.lock().expect("事件").push(event)
    });
    (host, running, events)
}

pub(crate) fn steam_host(root: PathBuf, steam_id: Arc<Mutex<Option<String>>>) -> Host {
    let inner = FixturePlatform::new(root.clone()).expect("夹具");
    let platform = FlagPlatform { inner, running: Arc::default(), steam_id };
    Host::new(Box::new(platform), sample_packs(), memory_library(root.clone()), false)
        .with_state_file(root.join("data/state.json"))
}

/// 夹具数据目录下的内存库。
pub(crate) fn memory_library(root: PathBuf) -> Box<dyn Library> {
    Box::new(MemoryLibrary::new(sample_library(), root.join("data").join("library")))
}
