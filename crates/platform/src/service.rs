//! 当前用户服务管理：仅精确归属入口，安装/启动只由显式调用触发。
use crate::{
    PlatformError, Result,
    ipc::{self, Request, Response},
    paths::PlatformPaths,
};
use serde::{Deserialize, Serialize};
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
static UNIFIED_PROCESS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// 仅统一程序入口注册自身能力；参数、环境和 Cargo feature 合并都不能冒充此身份。
pub fn register_unified_process() {
    UNIFIED_PROCESS.store(true, std::sync::atomic::Ordering::Relaxed);
}
#[derive(Debug, Serialize, Deserialize)]
pub struct ServiceReport {
    pub installed: bool,
    /// 当前用户登录触发器的实际状态；不存在任务时为 None。
    #[serde(default)]
    pub autostart: Option<bool>,
    pub running: bool,
    pub unsupported: bool,
    pub failed: bool,
    pub code: String,
}

/// 自动恢复只能启动已登记且开启自启的后台；IPC超时但发送者仍在运行时不重启。
#[cfg(any(windows, test))]
fn should_recover(report: &ServiceReport, running: bool, sender_active: bool) -> bool {
    report.installed && report.autostart == Some(true) && !report.failed
        && !report.unsupported && !running && !sender_active
}

#[cfg(test)]
mod recovery_tests {
    use super::*;

    #[test]
    fn recovery_requires_confirmed_autostart_and_no_active_sender() {
        let mut report = ServiceReport { installed: true, autostart: Some(true), running: false,
            unsupported: false, failed: false, code: "ok".into() };
        assert!(should_recover(&report, false, false));
        assert!(!should_recover(&report, true, false));
        assert!(!should_recover(&report, false, true));
        report.autostart = Some(false);
        assert!(!should_recover(&report, false, false));
        report.autostart = Some(true);
        report.failed = true;
        assert!(!should_recover(&report, false, false));
        report.failed = false;
        report.installed = false;
        assert!(!should_recover(&report, false, false));
    }

    #[cfg(windows)]
    #[test]
    fn manual_stop_applies_only_to_current_login() {
        let root = tempfile::tempdir().unwrap();
        let paths = PlatformPaths { data: root.path().to_owned() };
        assert!(!manual_stop_active(&paths).unwrap());
        // 无交互登录的构建主机没有WTS登录时间；此用例只在实际交互会话验证写读。
        if crate::windows::logon_stamp().is_err() { return; }
        write_manual_stop(&paths).unwrap();
        assert!(manual_stop_active(&paths).unwrap());
        std::fs::write(manual_stop_path(&paths).unwrap(), "0:1").unwrap();
        assert!(!manual_stop_active(&paths).unwrap());
        clear_manual_stop(&paths).unwrap();
        assert!(!manual_stop_active(&paths).unwrap());
    }
}
/// 缺字段为旧三程序布局；未知布局拒绝，不能按路径猜测并绕过清单完整性。
#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RuntimeLayout { #[default] Legacy, Unified }
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Installation {
    pub(crate) schema_version: u8,
    #[serde(default)]
    pub(crate) runtime_layout: RuntimeLayout,
    pub(crate) id: uuid::Uuid,
    pub(crate) launcher: PathBuf,
    pub(crate) daemon: PathBuf,
    pub(crate) launcher_hash: String,
    pub(crate) daemon_hash: String,
    #[serde(default)]
    pub(crate) cli_hash: String,
    #[serde(default)]
    pub(crate) desktop_hash: String,
}
pub struct ServiceManager {
    paths: PlatformPaths,
}
impl ServiceManager {
    pub fn new(paths: PlatformPaths) -> Self {
        Self { paths }
    }
    pub fn install(&self) -> Result<ServiceReport> {
        self.execute("install", None)
    }
    pub fn start(&self) -> Result<ServiceReport> {
        self.execute("start", None)
    }
    /// 只切换当前用户登录触发，不停止已经运行的后台。
    pub fn set_autostart(&self, enabled: bool) -> Result<ServiceReport> {
        self.execute(if enabled { "autostart-on" } else { "autostart-off" }, None)
    }
    pub fn stop(&self) -> Result<ServiceReport> {
        self.execute("stop", None)
    }
    pub fn status(&self) -> Result<ServiceReport> {
        self.execute("status", None)
    }
    /// 使用已授权的登录自启策略维护后台；不安装、不修改通知设置。
    pub fn recover(&self, resume_after_open: bool) -> Result<ServiceReport> {
        self.execute(if resume_after_open { "recover-resume" } else { "recover" }, None)
    }
    pub fn uninstall(&self) -> Result<ServiceReport> {
        self.execute("uninstall", None)
    }
    /// 从已认证的新事件唤醒后台，允许该事件作为本次运行的起点。
    pub fn start_for_event(&self, id: uuid::Uuid) -> Result<ServiceReport> {
        self.execute("start", Some(id))
    }
    fn execute(&self, action: &str, wake_id: Option<uuid::Uuid>) -> Result<ServiceReport> {
        #[cfg(not(windows))]
        {
            let _ = (action, wake_id);
            return Ok(ServiceReport {
                installed: false,
                autostart: None,
                running: false,
                unsupported: true,
                failed: false,
                code: "user_service_native_pending".into(),
            });
        }
        #[cfg(windows)]
        {
            // 1. status无安装时保持只读，不顺带初始化目录。
            if !self.paths.data.exists() && matches!(action, "status" | "recover" | "recover-resume") { return uninstalled_status(&self.paths); }
            if !self.paths.data.exists() && action != "install" {
                return Ok(ServiceReport {
                    installed: false,
                    autostart: None,
                    running: false,
                    unsupported: false,
                    failed: false,
                    code: "not_installed".into(),
                });
            }
            let security = self.paths.secure(action == "install")?;
            let _lock = management_lock(&self.paths.data)?;
            let manifest = self.paths.data.join("installation.json");
            if action == "install" && !manifest.exists() {
                prepare_install(&self.paths)?;
            }
            if !manifest.exists() && matches!(action, "status" | "recover" | "recover-resume") { return uninstalled_status(&self.paths); }
            if !manifest.exists() {
                return Err(PlatformError("installation_identity_missing"));
            }
            let install = read_installation(&self.paths)?;
            security
                .verify(&self.paths.data)
                .map_err(|_| PlatformError("unsafe_data_dir"))?;
            // 2. 先验证任务所有权；任何同名陌生任务都不能停止/替换/删除。
            let prior = windows_task(&self.paths, &install, "status")?;
            if prior.failed {
                return Ok(prior);
            }
            let maintenance = crate::update::maintenance_active(&self.paths)?;
            let action = if matches!(action, "recover" | "recover-resume") {
                // 升级或卸载正在维护队列时，自动恢复不可抢占显式控制。
                if !maintenance && prior.installed && prior.autostart == Some(true) {
                    let policy = windows_task(&self.paths, &install, "recovery-settings")?;
                    if policy.failed { return Ok(policy); }
                    if action == "recover-resume" { clear_manual_stop(&self.paths)?; }
                }
                if !maintenance && !manual_stop_active(&self.paths)? && should_recover(&prior, daemon_running(&self.paths), sender_locked(&self.paths.data)?) {
                    "start"
                } else {
                    "status"
                }
            } else { action };
            if action == "start" && !prior.installed { return Err(PlatformError("not_installed")); }
            // 维护中已接收的事件保留在原暂存路径，不允许事件唤醒抢占升级健康检查。
            if action == "start" && maintenance && wake_id.is_some() { return Ok(prior); }
            if matches!(action, "stop" | "uninstall") {
                // 只有普通主动停止需要会话标记；升级/卸载由维护标记隔离，避免维护结束后阻止恢复。
                if !maintenance { write_manual_stop(&self.paths)?; }
                match ipc::call(&self.paths, &Request::Stop) {
                    Ok(Response::Ok) => {
                        let end = Instant::now() + Duration::from_secs(45);
                        while sender_locked(&self.paths.data)? {
                            if Instant::now() > end {
                                return Err(PlatformError("shutdown_pending"));
                            }
                            std::thread::sleep(Duration::from_millis(100));
                        }
                    }
                    Err(_) => {
                        if sender_locked(&self.paths.data)? {
                            return Err(PlatformError("daemon_control_unavailable"));
                        }
                    }
                    _ => return Err(PlatformError("shutdown_rejected")),
                }
            }
            // 唤醒凭据只引用已认证、最近入站的暂存；普通启动不沿用旧凭据。
            if matches!(action, "install" | "autostart-on") || (action == "start" && wake_id.is_none()) { clear_manual_stop(&self.paths)?; }
            if action == "start" && !daemon_running(&self.paths) && !sender_locked(&self.paths.data)? {
                match wake_id {
                    Some(id) => {
                        // 只有验证了近期授权事件及其暂存记录后，才允许解除主动停止状态。
                        write_startup_trigger(&self.paths, id)?;
                        clear_manual_stop(&self.paths)?;
                    },
                    None => clear_startup_trigger(&self.paths)?,
                }
            }
            // status 已在归属验证阶段读取，不再启动第二个 PowerShell 进程。
            let mut report = if action == "status" { prior } else if action == "start" && maintenance {
                // 签名升级的显式健康验证不经过周期任务；只启动受验证的当前 daemon。
                if !daemon_running(&self.paths) && !sender_locked(&self.paths.data)? {
                    daemon_command(&self.paths, &install).spawn().map_err(|_| PlatformError("daemon_launch_failed"))?;
                }
                prior
            } else { match windows_task(&self.paths, &install, action) {
                Ok(report) => report,
                Err(error) => {
                    if action == "start" && wake_id.is_some() { clear_startup_trigger(&self.paths)?; }
                    return Err(error);
                }
            }};
            if action == "start" && report.failed && wake_id.is_some() {
                clear_startup_trigger(&self.paths)?;
            }
            if action == "install" && !report.failed {
                report = windows_task(&self.paths, &install, "status")?;
            }
            if action == "start" && !report.failed {
                let end = Instant::now() + Duration::from_secs(8);
                while !daemon_running(&self.paths) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(100));
                }
                if !daemon_running(&self.paths) {
                    report.failed = true;
                    report.code = "daemon_start_unconfirmed".into();
                }
            }
            report.running = daemon_running(&self.paths);
            if !report.running && sender_locked(&self.paths.data)? {
                report.failed = true;
                report.code = "daemon_health_unconfirmed".into();
            }
            Ok(report)
        }
    }
}
/// 首次配置可以先于安装；只有无安装残留、无发送者、无同名任务才报告未安装。
#[cfg(windows)]
fn uninstalled_status(paths: &PlatformPaths) -> Result<ServiceReport> {
    // 1. 缺清单而有安装文件或活动发送者属于损坏/归属未知，不能让UI重新安装覆盖。
    if paths.data.join("launcher.exe").exists() || paths.data.join("AgentNotify.exe").exists() || (paths.data.join("versions").exists() && !completed_uninstall(paths)?) {
        return Err(PlatformError("installation_identity_missing"));
    }
    if daemon_running(paths) || sender_locked(&paths.data)? {
        return Err(PlatformError("daemon_identity_missing"));
    }
    // 2. 只读探测当前用户同名任务；nil标识不用于认可、启动或修改任何任务。
    let probe = Installation {
        schema_version: 1, runtime_layout: RuntimeLayout::Legacy, id: uuid::Uuid::nil(), launcher: paths.data.join("launcher.exe"),
        daemon: PathBuf::new(), launcher_hash: String::new(), daemon_hash: String::new(),
        cli_hash: String::new(), desktop_hash: String::new(),
    };
    windows_task(paths, &probe, "probe-uninstalled")
}
pub fn daemon_running(paths: &PlatformPaths) -> bool {
    matches!(
        ipc::call(paths, &Request::Health),
        Ok(Response::Health { .. })
    )
}
#[cfg(windows)]
fn manual_stop_path(paths: &PlatformPaths) -> Result<PathBuf> {
    let path = paths.data.join("manual-stop-session");
    agentnotify_core::queue::reject_links(&path).map_err(|_| PlatformError("manual_stop_unavailable"))?;
    Ok(path)
}
/// 同一次 Windows 登录内的显式停止优先于周期恢复；不存在标记即允许正常启动。
pub fn manual_stop_active(paths: &PlatformPaths) -> Result<bool> {
    #[cfg(windows)] {
        let path = manual_stop_path(paths)?;
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() && meta.len() <= 64 => {
                let saved = std::fs::read_to_string(path).map_err(|_| PlatformError("manual_stop_unavailable"))?;
                Ok(saved == crate::windows::logon_stamp()?)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
            _ => Err(PlatformError("manual_stop_unavailable")),
        }
    }
    #[cfg(not(windows))] { let _ = paths; Ok(false) }
}
#[cfg(windows)]
fn write_manual_stop(paths: &PlatformPaths) -> Result<()> {
    let target = manual_stop_path(paths)?;
    let stamp = crate::windows::logon_stamp()?;
    let mut file = tempfile::NamedTempFile::new_in(&paths.data).map_err(|_| PlatformError("manual_stop_unavailable"))?;
    file.write_all(stamp.as_bytes()).map_err(|_| PlatformError("manual_stop_unavailable"))?;
    file.persist(target).map_err(|_| PlatformError("manual_stop_unavailable"))?;
    Ok(())
}
#[cfg(windows)]
fn clear_manual_stop(paths: &PlatformPaths) -> Result<()> {
    match std::fs::remove_file(manual_stop_path(paths)?) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(PlatformError("manual_stop_unavailable")),
    }
}
/// 记录最后一次异常退出的静态错误码；仅当前用户安全目录，原子替换，绝不记录正文或配置。
pub fn record_daemon_failure(paths: &PlatformPaths, code: &'static str) {
    let _ = (|| -> Result<()> {
        let security = paths.secure(false)?;
        let target = paths.data.join("daemon-failure.json");
        agentnotify_core::queue::reject_links(&target).map_err(|_| PlatformError("unsafe_diagnostic"))?;
        let value = serde_json::json!({"at": chrono::Utc::now().to_rfc3339(), "code": code});
        let mut file = tempfile::NamedTempFile::new_in(&paths.data).map_err(|_| PlatformError("diagnostic_unavailable"))?;
        file.write_all(&serde_json::to_vec(&value).map_err(|_| PlatformError("diagnostic_unavailable"))?).map_err(|_| PlatformError("diagnostic_unavailable"))?;
        security.verify(&paths.data).map_err(|_| PlatformError("unsafe_diagnostic"))?;
        file.persist(target).map_err(|_| PlatformError("diagnostic_unavailable"))?;
        Ok(())
    })();
}
/// 最近一次异常退出的时间与错误码；异常文件不影响后台或诊断页读取。
pub fn last_daemon_failure(paths: &PlatformPaths) -> Option<(String, String)> {
    let _security = paths.secure(false).ok()?;
    let target = paths.data.join("daemon-failure.json");
    agentnotify_core::queue::reject_links(&target).ok()?;
    if std::fs::metadata(&target).ok()?.len() > 1024 { return None; }
    let value: serde_json::Value = serde_json::from_slice(&std::fs::read(target).ok()?).ok()?;
    let at = value.get("at")?.as_str()?;
    let code = value.get("code")?.as_str()?;
    if chrono::DateTime::parse_from_rfc3339(at).is_err() || code.is_empty() || code.len() > 100 || !code.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') { return None; }
    Some((at.to_owned(), code.to_owned()))
}
/// wake不会创建安装任务；仅启动已存在且归属匹配的入口。
pub fn wake(paths: &PlatformPaths) -> Result<ServiceReport> {
    ServiceManager::new(paths.clone()).start()
}
/// Hook不等待计划任务启动；独立当前程序执行精确start，不修改注册入口。
pub fn wake_detached(paths: &PlatformPaths, id: uuid::Uuid) -> Result<()> {
    if !paths.data.join("installation.json").exists() {
        return Err(PlatformError("not_installed"));
    }
    let mut cmd =
        Command::new(std::env::current_exe().map_err(|_| PlatformError("launcher_unavailable"))?);
    cmd.arg("--data-dir")
        .arg(&paths.data)
        .arg("wake-event")
        .arg(id.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.spawn().map_err(|_| PlatformError("wake_failed"))?;
    Ok(())
}
/// 检查固定名称并拒绝链接，启动标记只在安全数据目录内使用。
fn startup_trigger_path(paths: &PlatformPaths) -> Result<PathBuf> {
    let path = paths.data.join("startup-trigger");
    agentnotify_core::queue::reject_links(&path).map_err(|_| PlatformError("startup_trigger_invalid"))?;
    Ok(path)
}
fn clear_startup_trigger(paths: &PlatformPaths) -> Result<()> {
    let path = startup_trigger_path(paths)?;
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(PlatformError("startup_trigger_unavailable")),
    }
}
fn validated_trigger(host: &crate::runtime::HostRuntime, id: uuid::Uuid, now: chrono::DateTime<chrono::Utc>) -> Result<chrono::DateTime<chrono::Utc>> {
    let path = host.queue.spool_path().join(format!("{id}.spool"));
    let envelope = host.queue.inspect_spool(&path).map_err(|_| PlatformError("startup_trigger_invalid"))?;
    host.admission.check_source(&envelope.adapter_output)?;
    let age = now.signed_duration_since(envelope.received_at);
    if age < chrono::Duration::seconds(-5) || age > chrono::Duration::seconds(120) {
        return Err(PlatformError("startup_trigger_expired"));
    }
    Ok(envelope.received_at)
}
#[cfg(windows)]
fn write_startup_trigger(paths: &PlatformPaths, id: uuid::Uuid) -> Result<()> {
    let host = crate::runtime::HostRuntime::open(paths.clone(), false)?;
    validated_trigger(&host, id, chrono::Utc::now())?;
    let path = startup_trigger_path(paths)?;
    let mut file = std::fs::OpenOptions::new().write(true).create(true).truncate(true).open(path)
        .map_err(|_| PlatformError("startup_trigger_unavailable"))?;
    file.write_all(id.to_string().as_bytes()).and_then(|_| file.sync_all())
        .map_err(|_| PlatformError("startup_trigger_unavailable"))
}
/// 消费启动凭据；无凭据或验证失败时使用真实启动时刻，绝不放宽来源授权。
pub fn take_startup_cutoff(host: &crate::runtime::HostRuntime, started: chrono::DateTime<chrono::Utc>) -> Result<chrono::DateTime<chrono::Utc>> {
    let path = startup_trigger_path(&host.paths)?;
    if !path.exists() { return Ok(started); }
    let id = std::fs::metadata(&path).ok().filter(|meta|meta.is_file() && meta.len()==36)
        .and_then(|_|std::fs::read(&path).ok())
        .and_then(|bytes| std::str::from_utf8(&bytes).ok().and_then(|text| uuid::Uuid::parse_str(text).ok()));
    let cutoff = id.and_then(|id| validated_trigger(host, id, started).ok()).unwrap_or(started);
    // 消费失败不能启动发送器，否则下次启动可能错误地复用旧凭据。
    clear_startup_trigger(&host.paths)?;
    Ok(cutoff.min(started))
}
pub(crate) fn management_lock(root: &Path) -> Result<std::fs::File> {
    let f = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join("service.lock"))
        .map_err(|_| PlatformError("service_lock_failed"))?;
    f.try_lock().map_err(|_| PlatformError("service_busy"))?;
    Ok(f)
}
fn sender_locked(root: &Path) -> Result<bool> {
    let path = root.join("sender.lock");
    if !path.exists() {
        return Ok(false);
    }
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_| PlatformError("sender_status_unavailable"))?;
    match f.try_lock() {
        Ok(()) => Ok(false),
        Err(std::fs::TryLockError::WouldBlock) => Ok(true),
        Err(_) => Err(PlatformError("sender_status_unavailable")),
    }
}
pub(crate) fn hash(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|_| PlatformError("binary_unavailable"))?;
    let mut digest = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|_| PlatformError("binary_unavailable"))?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
fn prepare_install(paths: &PlatformPaths) -> Result<()> {
    // 独立开发 CLI 不包含 GUI/daemon，不能登记成统一发行程序。
    if !UNIFIED_PROCESS.load(std::sync::atomic::Ordering::Relaxed) { return Err(PlatformError("unified_runtime_required")); }
    // 1. 统一发行物本身即运行程序；新安装仅落一个活动 EXE，不寻找或解包相邻程序。
    let source = std::env::current_exe().map_err(|_| PlatformError("launcher_unavailable"))?;
    let runtime = paths.data.join("AgentNotify.exe");
    if runtime.exists() { return Err(PlatformError("unowned_installation_files")); }
    let digest = hash(&source)?;
    let record = Installation {
        schema_version: 1, runtime_layout: RuntimeLayout::Unified,
        id: uuid::Uuid::new_v4(), launcher: runtime.clone(), daemon: runtime.clone(),
        launcher_hash: digest.clone(), daemon_hash: digest, cli_hash: String::new(), desktop_hash: String::new(),
    };
    let mut input = std::fs::File::open(&source).map_err(|_| PlatformError("binary_unavailable"))?;
    let mut output = std::fs::OpenOptions::new().write(true).create_new(true).open(&runtime)
        .map_err(|_| PlatformError("install_conflict"))?;
    std::io::copy(&mut input, &mut output).map_err(|_| PlatformError("install_copy_failed"))?;
    output.sync_all().map_err(|_| PlatformError("install_copy_failed"))?;
    // 2. create_new 不接管未登记程序；清单失败保留明确残留，供人工安全恢复。
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true)
        .open(paths.data.join("installation.json")).map_err(|_| PlatformError("install_conflict"))?;
    file.write_all(&serde_json::to_vec(&record).map_err(|_| PlatformError("installation_invalid"))?)
        .map_err(|_| PlatformError("install_write_failed"))?;
    file.sync_all().map_err(|_| PlatformError("install_write_failed"))?;
    // 新安装不能沿用上次卸载完成凭证；不以旧身份放行未来损坏状态。
    let receipt=paths.data.join("uninstall-complete.receipt");agentnotify_core::queue::reject_links(&receipt).map_err(|_|PlatformError("unsafe_uninstall_receipt"))?;
    if receipt.exists(){std::fs::remove_file(receipt).map_err(|_|PlatformError("install_write_failed"))?;}Ok(())
}
/// 每种布局限定精确根下路径，旧升级唯一额外别名为历史 launcher.exe。
fn valid_layout(paths: &PlatformPaths, i: &Installation) -> bool {
    match i.runtime_layout {
        RuntimeLayout::Legacy => i.launcher == paths.data.join("launcher.exe") && valid_daemon_path(paths, &i.daemon),
        RuntimeLayout::Unified => i.daemon == paths.data.join("AgentNotify.exe")
            && (i.launcher == i.daemon || i.launcher == paths.data.join("launcher.exe"))
            && i.launcher_hash == i.daemon_hash && i.cli_hash.is_empty() && i.desktop_hash.is_empty(),
    }
}
pub(crate) fn read_installation(paths: &PlatformPaths) -> Result<Installation> {
    let raw = std::fs::read(paths.data.join("installation.json"))
        .map_err(|_| PlatformError("installation_missing"))?;
    if raw.len() > 16384 {
        return Err(PlatformError("installation_invalid"));
    }
    agentnotify_core::queue::reject_links(&paths.data.join("installation.json")).map_err(|_| PlatformError("unsafe_installation"))?;
    let i: Installation =
        serde_json::from_slice(&raw).map_err(|_| PlatformError("installation_invalid"))?;
    agentnotify_core::queue::reject_links(&i.launcher).map_err(|_| PlatformError("unsafe_installation"))?;
    agentnotify_core::queue::reject_links(&i.daemon).map_err(|_| PlatformError("unsafe_installation"))?;
    if i.schema_version != 1
        || !valid_layout(paths, &i)
        || hash(&i.launcher)? != i.launcher_hash
        || hash(&i.daemon)? != i.daemon_hash
        || (!i.cli_hash.is_empty() && hash(&i.daemon.with_file_name("agentnotify.exe"))? != i.cli_hash)
        || (!i.desktop_hash.is_empty() && hash(&i.daemon.with_file_name("agentnotify-desktop.exe"))? != i.desktop_hash)
    {
        return Err(PlatformError("installation_modified"));
    }
    Ok(i)
}
/// 稳定Launcher等待独立daemon结束，使调度器生命周期不脱离真正后台。
pub fn launch(paths: PlatformPaths) -> Result<i32> {
    let result = launch_inner(&paths);
    if let Err(error) = &result { record_daemon_failure(&paths, error.0); }
    result
}
fn launch_inner(paths: &PlatformPaths) -> Result<i32> {
    let _security = paths.secure(false)?;
    let i = read_installation(paths)?;
    if manual_stop_active(paths)? || crate::update::maintenance_active(paths)? { return Ok(0); }
    Ok(daemon_command(paths, &i).status().map_err(|_| PlatformError("daemon_launch_failed"))?.code().unwrap_or(4))
}
/// 仅由通过安装清单校验的启动器或受控维护健康检查调用。
fn daemon_command(paths: &PlatformPaths, i: &Installation) -> Command {
    let mut cmd = Command::new(&i.daemon);
    cmd.arg("--data-dir").arg(&paths.data);
    if i.runtime_layout == RuntimeLayout::Unified { cmd.arg("daemon"); }
    cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd
}
#[cfg(windows)]
fn windows_task(paths: &PlatformPaths, i: &Installation, action: &str) -> Result<ServiceReport> {
    use base64::Engine;
    use std::os::windows::process::CommandExt;
    let script = include_str!("service_windows.ps1");
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    let sid = crate::windows::current_sid()?;
    // 路径通过JSON stdin传入脚本，不插值到PowerShell代码。
    let input = serde_json::json!({"action":action,"sid":sid,"id":i.id,"launcher":i.launcher,"root":paths.data,"arguments":format!("--data-dir \"{}\" launch-daemon",paths.data.display())});
    let mut child = Command::new("powershell.exe")
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &encoded,
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .spawn()
        .map_err(|_| PlatformError("scheduler_unavailable"))?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(serde_json::to_string(&input).unwrap().as_bytes())
        .map_err(|_| PlatformError("scheduler_input_failed"))?;
    let output = child
        .wait_with_output()
        .map_err(|_| PlatformError("scheduler_failed"))?;
    if !output.status.success() {
        return Err(PlatformError("scheduler_failed"));
    }
    serde_json::from_slice(&output.stdout).map_err(|_| PlatformError("scheduler_report_invalid"))
}

/// 版本目录必须是versions/<数字三段版本>/agentnotifyd.exe，不能靠清单指定任意执行路径。
fn valid_daemon_path(paths: &PlatformPaths, path: &Path) -> bool {
    let Some(version) = path.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()) else { return false; };
    valid_version(version) && path == paths.data.join("versions").join(version).join("agentnotifyd.exe")
}
pub(crate) fn valid_version(version: &str) -> bool {
    version.len() <= 40 && version.split('.').count() == 3 && version.split('.').all(|p| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit()) && p.parse::<u32>().is_ok() && (p == "0" || !p.starts_with('0')))
}
/// 只更新自身安装记录，任务和Hook的Launcher路径/字符串保持不变。
pub(crate) fn switch_installation(paths: &PlatformPaths, record: &Installation) -> Result<()> {
    let _lock = management_lock(&paths.data)?;
    if !valid_layout(paths, record) || hash(&record.launcher)? != record.launcher_hash || hash(&record.daemon)? != record.daemon_hash { return Err(PlatformError("installation_modified")); }
    crate::update::write_json(&paths.data.join("installation.json"), record)
}

/// Hook继续调用稳定launcher.exe，由安装记录定位当前CLI；版本CLI不递归转发。
pub fn dispatch_installed_cli(paths: &PlatformPaths, args: &[String]) -> Result<Option<i32>> {
    if std::env::current_exe().map_err(|_| PlatformError("launcher_unavailable"))? != paths.data.join("launcher.exe") { return Ok(None); }
    let _security = paths.secure(false)?;
    let record = read_installation(paths)?;
    if record.runtime_layout == RuntimeLayout::Unified || record.cli_hash.is_empty() { return Ok(None); }
    let mut command = Command::new(record.daemon.with_file_name("agentnotify.exe"));
    command.args(args);
    #[cfg(windows)] { use std::os::windows::process::CommandExt; command.creation_flags(0x08000000); }
    Ok(Some(command.status().map_err(|_| PlatformError("cli_launch_failed"))?.code().unwrap_or(4)))
}

/// 只有已验证归属的安装才能提供持久Hook入口，不能退回临时解压路径。
pub fn owned_launcher(paths: &PlatformPaths) -> Result<PathBuf> {
    let _security = paths.secure(false)?;
    Ok(read_installation(paths)?.launcher)
}
/// GUI从已安装版本启动；未安装时仅允许当前包相邻桌面程序。
pub fn open_desktop(paths: &PlatformPaths) -> Result<()> {
    let desktop = if paths.data.join("installation.json").exists() {
        let _security = paths.secure(false)?;
        let record = read_installation(paths)?;
        if record.runtime_layout == RuntimeLayout::Unified { record.daemon }
        else {
            if record.desktop_hash.is_empty() { return Err(PlatformError("desktop_version_missing")); }
            record.daemon.with_file_name("agentnotify-desktop.exe")
        }
    } else { std::env::current_exe().map_err(|_| PlatformError("launcher_unavailable"))? };
    let mut command = Command::new(&desktop);
    command.arg("--data-dir").arg(&paths.data);
    command.current_dir(desktop.parent().ok_or(PlatformError("desktop_version_missing"))?).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)] { use std::os::windows::process::CommandExt; command.creation_flags(0x08000000); }
    command.spawn().map_err(|_| PlatformError("desktop_launch_failed"))?;
    Ok(())
}

/// 卸载计划只接收经过安装清单及哈希验证的当前程序文件，不接收任意删除路径。
pub fn uninstall_runtime_files(paths: &PlatformPaths) -> Result<Vec<PathBuf>> {
    let i=read_installation(paths)?;
    let mut files=vec![i.launcher.clone(),i.daemon.clone()];
    if i.runtime_layout==RuntimeLayout::Legacy {
        let parent=i.daemon.parent().ok_or(PlatformError("installation_invalid"))?;
        files.push(parent.join("agentnotify.exe"));files.push(parent.join("agentnotify-desktop.exe"));
    }
    files.sort();files.dedup();Ok(files)
}
/// 只用于已验证本机交付文件的完整性快照，不读取凭据。
pub fn file_digest(path:&Path)->Result<String>{hash(path)}
/// GUI 已退出后报告卸载真实结果；只使用本工具固定文案及本机报告路径。
pub fn show_uninstall_result(completed:bool,report:&Path){
    #[cfg(windows)] {use std::os::windows::ffi::OsStrExt;
        let text=format!("{}\n\n结果报告：{}",if completed{"AgentNotify 已卸载。保留项以卸载预览为准。"}else{"AgentNotify 卸载未完成。请保留数据并交由 Agent 根据结果报告处理；不要重复删除目录。"},report.display());
        let text:Vec<u16>=std::ffi::OsStr::new(&text).encode_wide().chain(Some(0)).collect();let title:Vec<u16>="AgentNotify 卸载".encode_utf16().chain(Some(0)).collect();
        unsafe{windows_sys::Win32::UI::WindowsAndMessaging::MessageBoxW(std::ptr::null_mut(),text.as_ptr(),title.as_ptr(),windows_sys::Win32::UI::WindowsAndMessaging::MB_OK|windows_sys::Win32::UI::WindowsAndMessaging::MB_SETFOREGROUND);}
    }
    #[cfg(not(windows))] {let _=(completed,report);}
}

/// 仅检查当前用户桌面的固定产品快捷方式；目标和参数均匹配当前安装才归属。
pub fn owned_desktop_shortcut(paths:&PlatformPaths)->Result<Option<PathBuf>> {
    #[cfg(windows)] {
        use std::os::windows::process::CommandExt;
        use std::io::{Read,Seek,SeekFrom};
        let output=tempfile::tempfile().map_err(|_|PlatformError("shortcut_inspect_failed"))?;
        let script=r#"$ErrorActionPreference='Stop'; $r=[Console]::In.ReadToEnd()|ConvertFrom-Json; $p=Join-Path ([Environment]::GetFolderPath('Desktop')) 'AgentNotify.lnk'; if(Test-Path -LiteralPath $p){ $w=New-Object -ComObject WScript.Shell; $s=$w.CreateShortcut($p); $n={param($v) [IO.Path]::GetFullPath($v).TrimEnd('\').ToLowerInvariant()}; $target=&$n $s.TargetPath; $expected=&$n (Join-Path $r.root 'AgentNotify.exe'); $legacy=&$n (Join-Path $r.root 'launcher.exe'); $m=[regex]::Match($s.Arguments,'^--data-dir "([^"\r\n]+)"(?: desktop)?$'); if(($target-eq$expected-or$target-eq$legacy)-and$m.Success-and$m.Groups[1].Value-match'^(?:[A-Za-z]:[\\/]|\\\\[^\\/]+[\\/][^\\/]+)'-and(&$n $m.Groups[1].Value)-eq(&$n $r.root)){ $p|ConvertTo-Json -Compress } }"#;
        let mut child=Command::new("powershell.exe").args(["-NoProfile","-NonInteractive","-Command",script]).stdin(Stdio::piped()).stdout(output.try_clone().map_err(|_|PlatformError("shortcut_inspect_failed"))?).stderr(Stdio::null()).creation_flags(0x08000000).spawn().map_err(|_|PlatformError("shortcut_inspect_failed"))?;
        if let Some(mut input)=child.stdin.take(){input.write_all(serde_json::json!({"root":paths.data}).to_string().as_bytes()).map_err(|_|PlatformError("shortcut_inspect_failed"))?;}
        let end=Instant::now()+Duration::from_secs(5);loop{match child.try_wait().map_err(|_|PlatformError("shortcut_inspect_failed"))?{Some(s)if s.success()=>break,Some(_)=>return Err(PlatformError("shortcut_inspect_failed")),None if Instant::now()<end=>std::thread::sleep(Duration::from_millis(20)),None=>{let _=child.kill();let _=child.wait();return Err(PlatformError("shortcut_inspect_timeout"));}}}
        let mut output=output;output.seek(SeekFrom::Start(0)).map_err(|_|PlatformError("shortcut_inspect_failed"))?;let mut bytes=Vec::new();output.take(32769).read_to_end(&mut bytes).map_err(|_|PlatformError("shortcut_inspect_failed"))?;
        if bytes.len()>32768{return Err(PlatformError("shortcut_inspect_failed"));}if bytes.iter().all(u8::is_ascii_whitespace){return Ok(None)}
        let text=String::from_utf8(bytes).map_err(|_|PlatformError("shortcut_inspect_failed"))?;let path:PathBuf=serde_json::from_str(text.trim_start_matches('\u{feff}').trim()).map_err(|_|PlatformError("shortcut_inspect_failed"))?;
        agentnotify_core::queue::reject_links(&path).map_err(|_|PlatformError("unsafe_shortcut"))?;Ok(Some(path))
    }
    #[cfg(not(windows))] {let _=paths;Ok(None)}
}

#[cfg(windows)]
fn completed_uninstall(paths:&PlatformPaths)->Result<bool>{
 let Some(value)=crate::uninstall_receipt::installation(paths)?else{return Ok(false)};
 let prior:Installation=serde_json::from_value(value).map_err(|_|PlatformError("uninstall_receipt_invalid"))?;
 if prior.schema_version!=1||prior.id.is_nil()||!valid_layout(paths,&prior)||prior.launcher_hash.len()!=64||prior.daemon_hash.len()!=64{return Err(PlatformError("uninstall_receipt_invalid"));}
 Ok(true)
}
