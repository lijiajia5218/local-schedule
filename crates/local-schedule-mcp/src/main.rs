use schedule_core::mcp_server::McpServer;

fn parse_data_dir_arg() -> Option<String> {
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--data-dir" {
            match args.next() {
                Some(val) if !val.trim().is_empty() && !val.starts_with("--") => {
                    return Some(val);
                }
                _ => {
                    eprintln!("[local-schedule-mcp] 参数错误：--data-dir 需要提供有效的目录路径");
                    std::process::exit(2);
                }
            }
        }
        if let Some(rest) = arg.strip_prefix("--data-dir=") {
            if !rest.trim().is_empty() {
                return Some(rest.to_string());
            }
            eprintln!("[local-schedule-mcp] 参数错误：--data-dir= 后的目录路径不能为空");
            std::process::exit(2);
        }
        if arg == "--version" || arg == "-V" {
            eprintln!("local-schedule-mcp {}", env!("CARGO_PKG_VERSION"));
            std::process::exit(0);
        }
    }
    None
}

fn main() {
    let data_dir_override = parse_data_dir_arg();
    let server = McpServer::new(data_dir_override);
    if let Err(err) = server.run_stdio() {
        eprintln!("[local-schedule-mcp] 运行异常: {}", err);
        std::process::exit(1);
    }
}
