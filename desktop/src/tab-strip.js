export function bindNewTerminalGesture(bar, tabs, gap, getWorkspace, newTerminal) {
  bar.addEventListener("dblclick", event => {
    if (event.button !== 0 || (event.target !== tabs && event.target !== gap)) return;
    const workspace = getWorkspace();
    if (workspace) void newTerminal(workspace);
  });
}
