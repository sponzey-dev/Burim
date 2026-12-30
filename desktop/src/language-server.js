// One client per workspace and server family. All wire positions are UTF-16.
export function projectLanguage(path) {
  const ext = path.split("/").at(-1).match(/\.([^.]+)$/)?.[1].toLowerCase();
  if (ext === "py") return "python";
  if (ext === "tsx") return "typescriptreact";
  if (ext === "jsx") return "javascriptreact";
  if (/^[cm]?ts$/.test(ext)) return "typescript";
  if (/^[cm]?js$/.test(ext)) return "javascript";
}

export function position(text, index) {
  const before = text.slice(0, index);
  return { line: before.split("\n").length - 1, character: index - before.lastIndexOf("\n") - 1 };
}

export function offset(text, point) {
  const { line, character } = point ?? {};
  if (![line, character].every(n => Number.isSafeInteger(n) && n >= 0)) return null;
  let start = 0;
  for (let i = 0; i < line; i++) {
    start = text.indexOf("\n", start) + 1;
    if (!start) return null;
  }
  const end = text.indexOf("\n", start);
  const index = start + character;
  return index > (end < 0 ? text.length : end) || /[\udc00-\udfff]/.test(text[index]) ? null : index;
}

function initialize(rootUri, tsserver) {
  return {
    processId: null, rootUri, workspaceFolders: [{ uri: rootUri, name: "workspace" }],
    capabilities: {
      general: { positionEncodings: ["utf-16"] },
      workspace: { configuration: true },
      textDocument: {
        completion: { completionItem: { snippetSupport: false } }, definition: {},
        publishDiagnostics: { versionSupport: true },
      },
    },
    initializationOptions: tsserver ? {
      tsserver: { path: tsserver, useSyntaxServer: "never" },
      disableAutomaticTypingAcquisition: true, preferences: { includeCompletionsForModuleExports: false },
    } : {},
  };
}

export function languageSession(kind, start) {
  const documents = new Map();
  const requests = new Map();
  let connection, pending, generation = 0, seq = 0, version = 0, status = "idle";
  let outgoing = Promise.resolve();

  function state(value) {
    status = value;
    for (const doc of documents.values()) doc.status(value);
  }
  function stop(reason = "stopped") {
    generation++;
    pending = undefined;
    connection?.close();
    connection = undefined;
    outgoing = Promise.resolve();
    for (const request of requests.values()) request(null);
    requests.clear();
    for (const doc of documents.values()) {
      clearTimeout(doc.timer);
      doc.diagnostics([]);
    }
    state(reason);
  }
  function send(packet) {
    const active = connection;
    if (!active) return;
    outgoing = outgoing.then(() => {
      if (active === connection) return active.send({ jsonrpc: "2.0", ...packet });
    }).catch(() => { if (active === connection) stop(); });
  }
  function call(method, params) {
    const id = ++seq;
    return new Promise(resolve => {
      const timeout = setTimeout(() => {
        if (requests.has(id)) stop("failed");
      }, 15000);
      requests.set(id, result => {
        clearTimeout(timeout);
        requests.delete(id);
        resolve(result);
      });
      send({ id, method, params });
    });
  }
  function receive(packet) {
    if (!packet) return stop();
    const { method, params, id } = packet;
    if (!method) return requests.get(id)?.(packet.result ?? null);
    if (method === "textDocument/publishDiagnostics") {
      const doc = documents.get(params?.uri);
      if (doc && status === "ready" && doc.version === params.version && Array.isArray(params.diagnostics)) {
        doc.diagnostics(params.diagnostics);
      }
    } else if (method === "workspace/configuration" && Array.isArray(params?.items)) {
      const result = params.items.map(item =>
        item?.section === "python.analysis" ? { typeCheckingMode: "basic", diagnosticMode: "openFilesOnly" } : {});
      send({ id, result });
    } else if (id != null) {
      // No server-initiated edits, commands, dialogs or dynamic watchers.
      send({ id, error: { code: -32601, message: "Unsupported request" } });
    }
  }

  // typescript-language-server publishes unversioned diagnostics. Request
  // read-only diagnostics after didChange and tie the replies to that edit.
  function schedule(doc) {
    if (kind !== "typescript") return;
    clearTimeout(doc.timer);
    const revision = doc.version;
    doc.timer = setTimeout(async () => {
      const replies = await Promise.all(["syntacticDiagnosticsSync", "semanticDiagnosticsSync"].map(command =>
        call("workspace/executeCommand", { command: "typescript.tsserverRequest",
          arguments: [command, { file: doc.uri, includeLinePosition: true }] })));
      if (documents.get(doc.uri) !== doc || revision !== doc.version || status !== "ready") return;
      const point = p => ({ line: p?.line - 1, character: p?.offset - 1 });
      doc.diagnostics(replies.flatMap(reply => Array.isArray(reply?.body) ? reply.body.map(d => ({
        message: d.message ?? d.text, severity: d.category === "error" ? 1 : 2,
        range: { start: point(d.startLocation ?? d.start), end: point(d.endLocation ?? d.end) },
      })) : []));
    }, 300);
  }
  function open(doc) {
    doc.version = ++version;
    const { uri, languageId, text } = doc;
    send({ method: "textDocument/didOpen", params: { textDocument: { uri, languageId, text, version } } });
    schedule(doc);
  }
  async function connect(doc, run) {
    try {
      const client = await start(doc.id, packet => { if (run === generation) receive(packet); });
      if (run !== generation) { client.close(); return false; }
      connection = client;
      const result = await call("initialize", initialize(client.root, client.tsserver));
      if (run !== generation) return false;
      const caps = result?.capabilities;
      if (!caps?.completionProvider || !caps.definitionProvider ||
          (caps.positionEncoding && caps.positionEncoding !== "utf-16")) throw "failed";
      send({ method: "initialized", params: {} });
      state("ready");
      for (const d of documents.values()) open(d);
      return true;
    } catch (error) {
      if (run === generation) stop(["missing", "ambiguous"].includes(error) ? error : "failed");
      return false;
    }
  }
  function ensure(doc, retry = false) {
    if (documents.get(doc.uri) !== doc) return false;
    if (status === "ready") return true;
    if (pending) return pending;
    if (status !== "idle" && !retry) return false;
    state("connecting");
    return pending = connect(doc, ++generation);
  }
  return {
    attach(doc) {
      documents.set(doc.uri, doc);
      doc.status(status);
      if (status === "ready") open(doc);
    },
    change(doc, text, edited) {
      if (documents.get(doc.uri) !== doc) return;
      if (text !== doc.text) {
        doc.text = text;
        doc.definition = doc.completion = undefined;
        doc.version = ++version;
        doc.diagnostics([]);
        if (status === "ready") {
          send({ method: "textDocument/didChange", params: {
            textDocument: { uri: doc.uri, version }, contentChanges: [{ text }],
          } });
          schedule(doc);
        }
      }
      if (edited) void ensure(doc);
    },
    save(doc) {
      if (documents.get(doc.uri) === doc && status === "ready") {
        send({ method: "textDocument/didSave", params: { textDocument: { uri: doc.uri } } });
      }
    },
    retry: doc => ensure(doc, true),
    async request(doc, method, index) {
      const text = doc.text;
      const attempt = doc[method] = {};
      const current = () => documents.get(doc.uri) === doc && doc[method] === attempt && doc.text === text;
      if (!await ensure(doc) || !current() || status !== "ready") return null;
      const revision = doc.version;
      const result = await call("textDocument/" + method, {
        textDocument: { uri: doc.uri }, position: position(text, index),
      });
      return current() && revision === doc.version ? result : null;
    },
    detach(doc) {
      if (documents.get(doc.uri) !== doc) return;
      documents.delete(doc.uri);
      clearTimeout(doc.timer);
      if (!documents.size) stop("idle");
      else if (status === "ready") send({ method: "textDocument/didClose", params: { textDocument: { uri: doc.uri } } });
    },
  };
}
