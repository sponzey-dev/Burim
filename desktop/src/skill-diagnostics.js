export function createSkillDiagnostics(dialog, invoke) {
  const title = dialog.querySelector("#skill-diagnostics-title");
  const context = dialog.querySelector("#skill-diagnostics-context");
  const status = dialog.querySelector("#skill-diagnostics-status");
  const results = dialog.querySelector("#skill-diagnostics-results");
  const recheck = dialog.querySelector("#skill-diagnostics-recheck");
  const closeButton = dialog.querySelector("#skill-diagnostics-close");
  let request = 0;
  let selected;

  async function scan() {
    const token = ++request;
    const { initialContext, load, openFinding } = selected;
    const current = () => dialog.open && token === request;
    context.textContent = initialContext;
    status.textContent = "Checking files…";
    results.replaceChildren();
    recheck.disabled = true;
    try {
      const { summary, report, error } = await load();
      if (!current()) return;
      context.textContent = summary;
      if (error) {
        status.textContent = `Cannot inspect installation. ${error}`;
        return;
      }
      status.textContent = report.findings.length ? `Overall risk · ${report.risk}` : "No findings.";
      for (const finding of report.findings) {
        const row = results.ownerDocument.createElement("li");
        const canOpen = openFinding && finding.line;
        const location = results.ownerDocument.createElement(canOpen ? "button" : "span");
        location.textContent = finding.line ? `${finding.path} · line ${finding.line}` : finding.path;
        if (canOpen) {
          location.type = "button";
          location.addEventListener("click", () => {
            if (current()) openFinding({ path: finding.path, line: finding.line });
          });
        }
        const reason = results.ownerDocument.createElement("span");
        reason.textContent = `${finding.risk} · ${finding.category} · ${finding.message}`;
        row.append(location, reason);
        results.append(row);
      }
    } catch (error) {
      if (current()) status.textContent = String(error);
    } finally {
      if (current()) recheck.disabled = false;
    }
  }

  function open(label, selection) {
    if (dialog.open) return;
    selected = selection;
    title.textContent = label;
    dialog.showModal();
    return scan();
  }

  function close() {
    if (!dialog.open) return;
    request++;
    selected = undefined;
    dialog.close();
  }

  closeButton.addEventListener("click", close);
  dialog.addEventListener("cancel", (event) => {
    event.preventDefault();
    close();
  });
  recheck.addEventListener("click", () => scan());

  return {
    openSource(name, scope, openFile) {
      return open(`Source diagnostics · ${name}`, {
        owner: null,
        initialContext: `${scope.profile} · ${scope.repository}`,
        async load() {
          const report = await invoke("skills_source_diagnostics", {
            name, repository: scope.repository, revision: scope.revision,
          });
          return { summary: `${scope.profile} · ${report.path}`, report };
        },
        openFinding: (location) => openFile(name, scope, location),
      });
    },
    openInstallation(placement, scopeLabel, clientLabel) {
      const heading = `${scopeLabel} · ${clientLabel}`;
      return open(`Installation diagnostics · ${placement.name}`, {
        owner: placement.id,
        initialContext: `${heading}\nInstallation: ${placement.targetPath}/${placement.name}`,
        async load() {
          const diagnostic = await invoke("skills_installation_diagnostics", { request: placement });
          const summary = [
            heading,
            `Installation: ${diagnostic.installation_path}`,
            diagnostic.destination && `Link destination: ${diagnostic.destination}`,
          ].filter(Boolean).join("\n");
          return { summary, report: diagnostic.report.Ok, error: diagnostic.report.Err };
        },
      });
    },
    leave(owner) {
      if (selected?.owner === owner) close();
    },
  };
}
