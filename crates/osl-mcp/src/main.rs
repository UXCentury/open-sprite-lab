fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        eprintln!("osl-mcp: OpenSpriteLab MCP server (stdio)\n\n  --file <path.osl>  project file to edit (default: ~/.openspritelab/live.osl, watched by the editor)\n  --memory           don't touch any file");
        return;
    }
    osl_mcp::run_stdio(osl_mcp::parse_args(&args));
}
