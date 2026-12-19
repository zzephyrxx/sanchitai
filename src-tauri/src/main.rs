// 三尺台桌面壳入口（Tauri v2）
// 纯离线应用：前端为 Vite 产物，本地数据在 WebView IndexedDB 中
// 支持 `--mcp-stdio` 双态无缝 MCP 命令行桥接模式（无需启动 GUI 窗口）
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    if std::env::args().any(|arg| arg == "--mcp-stdio") {
        sanchitai_lib::mcp::stdio::run_mcp_stdio();
        return;
    }
    sanchitai_lib::run()
}
