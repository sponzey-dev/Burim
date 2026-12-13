import { bindMessage, bindText, profileName, renderMessage, t } from "./i18n.js";

const riskLabel = (risk) => t("diagnostic.risk_" + risk.toLowerCase());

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
    bindText(context, initialContext);
    bindMessage(status, "diagnostic.checking");
    results.replaceChildren();
    recheck.disabled = true;
    try {
      const { summary, report, error } = await load();
      if (!current()) return;
      bindText(context, summary);
      if (error) {
        bindMessage(status, "diagnostic.cannot_inspect", { detail: error });
        return;
      }
      if (report.findings.length) {
        bindText(status, () => t("diagnostic.risk", { risk: riskLabel(report.risk) }));
      } else {
        bindMessage(status, "diagnostic.no_findings");
      }
      for (const finding of report.findings) {
        const row = results.ownerDocument.createElement("li");
        const canOpen = openFinding && finding.line;
        const location = results.ownerDocument.createElement(canOpen ? "button" : "span");
        if (finding.line) bindMessage(location, "diagnostic.location", { path: finding.path, line: finding.line });
        else bindText(location, finding.path);
        if (canOpen) {
          location.type = "button";
          location.addEventListener("click", () => {
            if (current()) openFinding({ path: finding.path, line: finding.line });
          });
        }
        const reason = results.ownerDocument.createElement("span");
        bindText(reason, () => {
          const category = t("diagnostic.category_" + finding.category.toLowerCase());
          const detail = finding.text ? renderMessage(finding.text) : finding.message;
          return `${riskLabel(finding.risk)} · ${category} · ${detail}`;
        });
        row.append(location, reason);
        results.append(row);
      }
    } catch (error) {
      if (current()) bindText(status, () => renderMessage(error));
    } finally {
      if (current()) recheck.disabled = false;
    }
  }

  function open(label, selection) {
    if (dialog.open) return;
    selected = selection;
    bindText(title, label);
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
      return open(() => t("diagnostic.source_title", { name }), {
        owner: null,
        initialContext: () => `${profileName(scope.profile)} · ${scope.repository}`,
        async load() {
          const report = await invoke("skills_source_diagnostics", {
            name, repository: scope.repository, revision: scope.revision,
          });
          return { summary: () => `${profileName(scope.profile)} · ${report.path}`, report };
        },
        openFinding: (location) => openFile(name, scope, location),
      });
    },
    openInstallation(placement, scopeKey, clientLabel) {
      const heading = () => `${t(scopeKey)} · ${clientLabel}`;
      return open(() => t("diagnostic.installation_title", { name: placement.name }), {
        owner: placement.id,
        initialContext: () => [heading(), t("diagnostic.installation_path", { path: `${placement.targetPath}/${placement.name}` })].join("\n"),
        async load() {
          const diagnostic = await invoke("skills_installation_diagnostics", { request: placement });
          const summary = () => [
            heading(),
            t("diagnostic.installation_path", { path: diagnostic.installation_path }),
            diagnostic.destination && t("diagnostic.link_destination", { path: diagnostic.destination }),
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
