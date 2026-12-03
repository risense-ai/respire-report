mod health;
mod runner;
/// 在独立进程中运行既有后台循环，不依赖 GUI 生命周期。
pub fn run(paths: agentnotify_platform::paths::PlatformPaths) -> agentnotify_platform::Result<()> {
    let result = runner::run(paths.clone());
    // 记录具体的退出原因，而非仅在不可见的后台进程 stderr 输出。
    if let Err(error) = &result { agentnotify_platform::service::record_daemon_failure(&paths, error.0); }
    result
}
