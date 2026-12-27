"use strict";
const $ = (selector, root = document) => root.querySelector(selector);
const $$ = (selector, root = document) => [...root.querySelectorAll(selector)];
const page = document.body.dataset.page;
const admin = document.body.dataset.admin === "true";
const dialog = $("dialog");
const toast = $(".toast");
const esc = (s) =>
  String(s ?? "")
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
const icon = (name) =>
  `<svg class="icon" aria-hidden="true"><use href="/static/icons.svg#${name}"></use></svg>`;
const button = (action, ic, label = action, cls = "") =>
  `<button type="button" class="${cls}" data-do="${action}">${icon(ic)}${da[label]}</button>`;
const plain = (action, ic, label = action) =>
  `<button type="button" class="plain" data-do="${action}" aria-label="${da[label]}" title="${da[label]}">${icon(ic)}</button>`;
const field = (name, label = name, value = "", attrs = "required") =>
  `<label>${da[label]}<input name="${name}" value="${esc(value)}" ${attrs}></label>`;
const area = (value = "", hint = "bodyHint") =>
  `<textarea name="body" aria-label="${da.text}" placeholder="${da[hint]}">${esc(value)}</textarea>`;
const check = (name, checked = false) =>
  `<label class="inline"><input name="${name}" type="checkbox" ${checked ? "checked" : ""}>${da[name]}</label>`;
const select = (name, options, selected, label = name) =>
  `<label>${da[label]}<select name="${name}">${Object.entries(options)
    .map(
      ([v, k]) =>
        `<option value="${v}" ${String(selected) === v ? "selected" : ""}>${da[k]}</option>`,
    )
    .join("")}</select></label>`;
const submit = (key) =>
  `<button class="primary" type="submit">${da[key]}</button>`;
const form = (body, key = "save") =>
  `<form method="post">${body}${submit(key)}</form>`;
const valueOf = (f) => Object.fromEntries(new FormData(f));
const refresh = () => location.reload();
const time = (seconds) => new Date(Number(seconds) * 1000);
const formatDate = (seconds) =>
  time(seconds).toLocaleString("da-DK", {
    day: "numeric",
    month: "short",
    hour: "2-digit",
    minute: "2-digit",
  });
const shareURL = (key) => location.origin + "/s/" + key;
const listPicker = () =>
  `<label>${da.list}<select name="list">${$("#lists").innerHTML}</select></label>`;
let toastTimer,
  pollTimer,
  onExit,
  dirty = false;
function notify(msg) {
  clearTimeout(toastTimer);
  const root = dialog.open ? dialog : document.body;
  root.append(toast);
  toast.textContent = msg;
  toast.hidden = false;
  toastTimer = setTimeout(() => (toast.hidden = true), 4000);
}
function report(err) {
  notify(err.message || da.internal);
}
async function api(path, body, svg = false) {
  const multipart = body instanceof FormData;
  let res;
  try {
    res = await fetch("/api/" + path, {
      method: "POST",
      headers: {
        "X-PocketKit": "1",
        ...(!multipart && { "Content-Type": "application/json" }),
      },
      body: multipart ? body : JSON.stringify(body),
    });
  } catch {
    throw Error(da.network);
  }
  if (!res.ok) {
    const msg = await res.text();
    throw Error(Object.values(da).includes(msg) ? msg : da.invalid);
  }
  return svg ? res.blob() : res.json();
}
async function mutate(op, data = {}, path = "edit") {
  await api(path, { op, ...data });
  if (op === "logout" || op === "all") location.assign("/");
  else refresh();
}
function modal(title, html, handler) {
  clearInterval(pollTimer);
  onExit = null;
  document.body.append(toast);
  toast.hidden = true;
  dialog.innerHTML = `<header><h2 id="modal-heading">${da[title]}</h2>${plain("close", "close")}</header>${html}`;
  if (!dialog.open) dialog.showModal();
  dialog.scrollTop = 0;
  if (handler) bind($("form", dialog), handler);
  $(
    "input:not([type=hidden],[type=file],[type=checkbox]),textarea",
    dialog,
  )?.focus();
}
function bind(f, handler) {
  f.onsubmit = async (e) => {
    e.preventDefault();
    const b = $("button[type=submit],button:not([type])", f);
    if (b.disabled) return;
    const text = b.innerHTML;
    b.disabled = true;
    b.setAttribute("aria-busy", "true");
    if (!b.classList.contains("plain")) b.textContent = da.loading;
    try {
      await handler(valueOf(f), f);
    } catch (err) {
      report(err);
    } finally {
      b.disabled = false;
      b.removeAttribute("aria-busy");
      b.innerHTML = text;
    }
  };
}
async function closeDialog() {
  if (onExit) {
    try {
      await onExit();
    } catch (err) {
      if (!dirty || !window.confirm(err.message + " " + da.confirmLose))
        throw err;
      dirty = false;
    }
  }
  clearInterval(pollTimer);
  dialog.close();
  dialog.replaceChildren();
}
dialog.oncancel = (e) => {
  e.preventDefault();
  closeDialog().catch(report);
};
dialog.onclick = (e) => {
  if (e.target === dialog) {
    const r = dialog.getBoundingClientRect();
    if (
      e.clientX < r.left ||
      e.clientX > r.right ||
      e.clientY < r.top ||
      e.clientY > r.bottom
    )
      closeDialog().catch(report);
  }
};
function confirmAction(title, fn) {
  modal(title, form(`<p>${da.confirm}</p>`, title), fn);
}
function deletion(id, op) {
  if (!id) return;
  const f = $("form", dialog);
  f.insertAdjacentHTML(
    "beforeend",
    button("delete", "trash", "delete", "danger"),
  );
  $("[data-do=delete]", f).onclick = () =>
    confirmAction("delete", () => mutate(op, { id }));
}
async function copy(text) {
  try {
    await navigator.clipboard.writeText(text);
    notify(da.copied);
  } catch {
    throw Error(da.copyError);
  }
}
function saveFile(url, name) {
  const link = document.createElement("a");
  link.href = url;
  link.download = name;
  link.click();
}
function saveBlob(blob, name) {
  const url = URL.createObjectURL(blob);
  saveFile(url, name);
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}
function note(row, initial = "") {
  let id = Number(row?.dataset.id || 0),
    version = Number(row?.dataset.version || 0),
    timer;
  const title = row ? $("[data-title]", row).dataset.title : "";
  const body = row ? $("[data-body]", row).dataset.body : initial;
  modal(
    id ? "note" : "newNote",
    form(`${field("title", "noteTitle", title, 'maxlength="300"')}${area(body, "noteBody")}
 <div class="bar">${plain("pinNote", "pin", row?.dataset.pinned === "true" ? "unpin" : "pin")}${plain("sendNote", "send", "snapshot")}${plain("lines", "tasks", "lines")}${plain("trashNote", "trash", "delete")}<small role="status"></small></div>`),
    closeDialog,
  );
  const f = $("form", dialog),
    status = $("small", f);
  f.className = "editor";
  let saved = JSON.stringify(valueOf(f)),
    pending;
  async function flush() {
    clearTimeout(timer);
    if (pending) await pending;
    const values = valueOf(f),
      next = JSON.stringify(values);
    if (
      saved === next ||
      (!id && !values.title.trim() && !values.body.trim())
    ) {
      dirty = false;
      return;
    }
    status.textContent = da.saving;
    pending = api("edit", { op: "note", id, version, ...values })
      .then((res) => {
        id = res.id;
        version = res.version;
        saved = next;
        dirty = JSON.stringify(valueOf(f)) !== next;
        status.textContent = dirty ? da.saving : da.saved;
      })
      .catch((err) => {
        status.textContent = "";
        throw err;
      })
      .finally(() => (pending = null));
    await pending;
    if (dirty) await flush();
  }
  f.oninput = () => {
    dirty = true;
    clearTimeout(timer);
    timer = setTimeout(() => flush().catch(report), 750);
  };
  onExit = async () => {
    await flush();
    if (id) refresh();
  };
  $(".bar", f).onclick = async (e) => {
    const op = e.target.closest("button")?.dataset.do;
    if (!op) return;
    try {
      if (op === "trashNote") {
        clearTimeout(timer);
        if (pending) await pending;
        dirty = false;
        if (!id) {
          dialog.close();
          return;
        }
        confirmAction("delete", () => mutate("deleteNote", { id }));
        return;
      }
      await flush();
      if (!id) throw Error(da.invalid);
      if (op === "pinNote") await mutate("pin", { id });
      if (op === "sendNote") send({ note: id });
      if (op === "lines")
        modal(
          "lines",
          form(`<p>${da.linesHint}</p>${listPicker()}`, "new"),
          (d) => mutate("lines", { id, list: +d.list }),
        );
    } catch (err) {
      report(err);
    }
  };
}
window.addEventListener("beforeunload", (e) => {
  if (dirty) {
    e.preventDefault();
    e.returnValue = true;
  }
});
function task(row, list) {
  const d = row?.dataset || {},
    id = Number(d.id || 0);
  modal(
    id ? "task" : "newTask",
    form(
      field(
        "body",
        "task",
        row ? $(".entry span", row).textContent : "",
        'required maxlength="2000"',
      ) +
        listPicker() +
        field("deadline", "deadline", d.deadline, 'type="date"') +
        select("priority", { 0: "normal", 1: "medium", 2: "high" }, d.priority),
    ),
    (v) => mutate("task", { ...v, id, list: +v.list, priority: +v.priority }),
  );
  if (list) $("dialog select").value = list;
  if (id) $("dialog select").disabled = true;
  if (id)
    $("dialog form").insertAdjacentHTML(
      "beforeend",
      `<input type="hidden" name="list" value="${d.list}">`,
    );
  deletion(id, "deleteTask");
}
function invite(b) {
  const id = +b.closest("section").dataset.list;
  const names = b.dataset.members.split(", ").filter(Boolean);
  modal(
    "invite",
    form(
      field("title", "username") +
        names
          .map(
            (n) =>
              `<div class="bar">${esc(n)}${plain("remove", "close", "remove")}</div>`,
          )
          .join(""),
      "invite",
    ),
    (d) => mutate("invite", { id, ...d }),
  );
  $$("dialog .bar button").forEach(
    (el, i) =>
      (el.onclick = () =>
        mutate("remove", { id, title: names[i] }).catch(report)),
  );
  if (b.dataset.first === "false") deletion(id, "deleteList");
}
function shortcut(row) {
  const d = row?.dataset || {},
    id = +(d.id || 0);
  modal(
    id ? "shortcut" : "newShortcut",
    form(
      field("title", "name", row ? $(".external span", row).textContent : "") +
        field(
          "url",
          "url",
          row ? $("a", row).href : "",
          'type="url" required placeholder="https://"',
        ) +
        select(
          "icon",
          Object.fromEntries(
            [
              "globe",
              "photo",
              "file",
              "tool",
              "cloud",
              "star",
              "grid",
              "link",
            ].map((k) => [k, k]),
          ),
          d.icon,
        ) +
        field(
          "position",
          "position",
          d.position || 0,
          'type="number" required',
        ) +
        (admin ? check("global", d.global === "true") : ""),
    ),
    (v) =>
      mutate("shortcut", {
        ...v,
        id,
        position: +v.position,
        global: !!v.global,
      }),
  );
  deletion(id, "deleteShortcut");
}
function account(op, row) {
  const d = (row || $("#users"))?.dataset || {},
    id = +(d.id || 0);
  if (["enable", "disable", "all", "logout"].includes(op)) {
    const go = () => mutate(op, { id }, "account");
    return op === "logout" ? go() : confirmAction(op, go);
  }
  const limit = (key) =>
    field(key, key, d[key], 'type="number" required min="1" max="1048576"');
  modal(
    op === "user" ? "newUser" : op,
    form(
      (op === "user" ? field("name", "username") : "") +
        (op !== "limits"
          ? field(
              "password",
              "password",
              "",
              'type="password" autocomplete="new-password" minlength="10" required',
            )
          : "") +
        (op !== "reset" ? limit("quota") + limit("cap") : ""),
    ),
    (v) =>
      mutate(
        op,
        { ...v, id, cap: +v.cap || 0, quota: +v.quota || 0 },
        "account",
      ),
  );
}

const ttlPicker = () =>
  select(
    "ttl",
    { 300: "minutes", 3600: "hour", 86400: "day", 604800: "week" },
    86400,
  );
const passwordInput = (locked) =>
  locked
    ? field(
        "password",
        "password",
        "",
        'type="password" required autocomplete="off"',
      )
    : "";
const uploadBox = () =>
  `<div><label class="drop">${icon("send")}<strong>${da.fileHint}</strong><small>${da.pasteHint}</small><input type="file" name="file"></label><button type="button" class="danger" data-do="removeFile" hidden>${da.removeFile}</button></div>`;
function choose(file) {
  const input = $(".drop input");
  if (!input || !file) return;
  const dt = new DataTransfer();
  dt.items.add(file);
  input.files = dt.files;
  input.dispatchEvent(new Event("change", { bubbles: true }));
}
document.addEventListener("change", (e) => {
  if (e.target.type !== "file") return;
  const f = e.target.files[0];
  $("[data-do=removeFile]").hidden = !f;
  $(".drop strong").textContent = f ? f.name : da.fileHint;
  const text = $("textarea", e.target.form);
  if (text) text.disabled = !!f;
});
function acceptFile(file) {
  if (!file) return;
  if (!$(".drop") && !dialog.open && $(".shell"))
    send(page === "clipboard" ? { kind: "clip" } : {});
  choose(file);
}
document.addEventListener("paste", (e) => {
  if (e.clipboardData.files.length) {
    e.preventDefault();
    acceptFile(e.clipboardData.files[0]);
  } else if (
    page === "clipboard" &&
    !dialog.open &&
    !e.target.matches("input,textarea")
  ) {
    e.preventDefault();
    send({ kind: "clip" });
    $("dialog textarea").value = e.clipboardData.getData("text");
  }
});
document.addEventListener("dragover", (e) => {
  e.preventDefault();
  $(".drop")?.classList.add("over");
});
document.addEventListener("dragleave", () =>
  $(".drop")?.classList.remove("over"),
);
document.addEventListener("drop", (e) => {
  e.preventDefault();
  $(".drop")?.classList.remove("over");
  acceptFile(e.dataTransfer.files[0]);
});
async function createItem(meta, file) {
  const data = new FormData();
  data.append("meta", JSON.stringify(meta));
  if (file?.name) data.append("file", file);
  return api("item", data);
}
function send(source = {}) {
  const clip = source.kind === "clip",
    request = source.kind === "request";
  const content = request
    ? `<p>${da.requestHint}</p>`
    : source.note || source.clip
      ? ""
      : uploadBox() + area();
  const options = clip
    ? ""
    : (request
        ? ""
        : select(
            "kind",
            { link: "publicLink", user: "user", code: "code" },
            "link",
            "via",
          ) + field("recipient", "recipient", "", 'autocomplete="off"')) +
      field(
        "password",
        "passwordOpt",
        "",
        'type="password" autocomplete="new-password"',
      ) +
      check("once");
  modal(
    clip ? "newClip" : request ? "request" : source.note ? "snapshot" : "send",
    form(
      content + ttlPicker() + options,
      clip ? "save" : request ? "createLink" : "send",
    ),
    async (v) => {
      const { file, ...values } = v;
      const meta = { ...values, ...source, ttl: +v.ttl, once: !!v.once };
      if (
        !request &&
        !source.clip &&
        !source.note &&
        !v.body?.trim() &&
        !file?.name
      )
        throw Error(da.choose);
      const result = await createItem(meta, file);
      if (clip) return refresh();
      detail({ ...result, kind: meta.kind });
    },
  );
  const f = $("form", dialog);
  if (f.elements.kind) {
    const sync = () => {
      const kind = f.elements.kind.value;
      f.elements.recipient.parentElement.hidden = kind !== "user";
      f.elements.recipient.required = kind === "user";
      f.elements.ttl.parentElement.hidden = kind === "code";
      $("button[type=submit]", f).textContent =
        da[
          kind === "code"
            ? "createCode"
            : kind === "user"
              ? "send"
              : "createLink"
        ];
    };
    f.elements.kind.onchange = sync;
    sync();
  }
}
async function renderQR(body, target) {
  const blob = await api("qr", { body }, true);
  if (!target.isConnected) return;
  const url = URL.createObjectURL(blob);
  target.innerHTML = `<img alt="${da.qr}" src="${url}"><a href="${url}" download="PocketKit.svg">${da.download}</a>`;
  $("img", target).onload = () => {
    setTimeout(() => URL.revokeObjectURL(url), 600000);
  };
}
function poll(fn) {
  const run = () =>
    fn().catch((err) => {
      clearInterval(pollTimer);
      report(err);
    });
  pollTimer = setInterval(run, 3000);
  run();
}
function detail(d) {
  const id = +d.id;
  const expires = `<small>${da.expires} ${formatDate(d.expires)}</small>`;
  if (d.kind === "code") {
    modal(
      "code",
      `<div class="stack"><div class="number">${esc(d.code)}</div>${expires}<p>${da.codeHint}</p><div id="approval"></div></div>`,
    );
    const box = $("#approval");
    poll(async () => {
      const state = await api("share", { op: "watch", id });
      if (!box.isConnected) return;
      if (state.approved) {
        box.textContent = da.approved;
        clearInterval(pollTimer);
        return;
      }
      if (state.check && box.dataset.check !== state.check) {
        box.dataset.check = state.check;
        box.innerHTML = `<strong>${da.check} · ${esc(state.check)}</strong><div class="bar">${button("approve", "check", "approve", "primary")}${button("reject", "close")}</div>`;
        box.onclick = async (e) => {
          const op = e.target.closest("button")?.dataset.do;
          if (!op) return;
          try {
            await api("share", { op, id, check: state.check });
            box.dataset.check = "";
            box.textContent = op === "approve" ? da.approved : "";
          } catch (err) {
            report(err);
          }
        };
      }
    });
  } else if (d.kind === "user") {
    modal("sent", expires);
  } else {
    const url = shareURL(d.key);
    modal(
      "newLink",
      `<div class="stack">${field("url", "link", url, "readonly")}${button("copyLink", "copy", "copyLink", "primary")}<div class="qr"></div>${expires}</div>`,
    );
    $("dialog [data-do=copyLink]").onclick = (e) => {
      e.stopPropagation();
      copy(url).catch(report);
    };
    $("dialog input").onclick = (e) => e.target.select();
    renderQR(url, $(".qr")).catch(report);
  }
  if (["shares", "home"].includes(page)) onExit = refresh;
}
function claimForm(root) {
  root.innerHTML = form(
    field(
      "code",
      "enterCode",
      "",
      'inputmode="numeric" pattern="[0-9]{6}" maxlength="6" required autocomplete="one-time-code"',
    ),
    "receive",
  );
  bind($("form", root), async (v) => {
    const { key } = await api("share", { op: "claim", ...v });
    location.assign("/s/" + key);
  });
  $("input", root).focus();
}
function receive() {
  modal(
    "receive",
    '<div id="claim"></div><div class="menu">' +
      button("request", "link") +
      '<a href="/shares">' +
      icon("receive") +
      da.incoming +
      "</a></div>",
  );
  claimForm($("#claim"));
}
function showText(root, body) {
  root.innerHTML = `<pre></pre><div class="bar">${button("copyText", "copy", "copy")}${button("saveText", "receive", "download")}</div>`;
  $("pre", root).textContent = body;
  $("[data-do=copyText]", root).onclick = () => copy(body).catch(report);
  $("[data-do=saveText]", root).onclick = () =>
    saveBlob(new Blob([body]), "PocketKit.txt");
  try {
    const url = new URL(body);
    if (
      ["https:", "http:"].includes(url.protocol) &&
      !body.trim().match(/\s/)
    ) {
      const a = document.createElement("a");
      a.textContent = da.open;
      a.href = url.href;
      a.rel = "noopener noreferrer";
      a.target = "_blank";
      $(".bar", root).append(a);
    }
  } catch {}
}
function take(root, d) {
  root.innerHTML = form(passwordInput(d.locked === "true"), "get");
  bind($("form", root), async (v) => {
    const res = await api("share", { op: "take", key: d.key, ...v });
    if (res.download) {
      saveFile("/download/" + res.download, "");
      root.textContent = da.downloadReady;
    } else showText(root, res.body);
  });
}
function guest(root) {
  const d = root.dataset;
  if (page === "receive") return claimForm(root);
  switch (d.kind) {
    case "missing":
      break;
    case "waiting":
      root.innerHTML = `<h1>${da.waiting}</h1><p>${da.waitHint}</p><div class="number">${esc(d.check)}</div>`;
      poll(async () => {
        if ((await api("share", { op: "status", key: d.key })).approved)
          refresh();
      });
      break;
    case "request":
      root.innerHTML =
        `<h1>${da.requestTitle}</h1>` +
        form(uploadBox() + passwordInput(d.locked === "true"), "upload");
      bind($("form", root), async (v) => {
        if (!v.file.name) throw Error(da.choose);
        await createItem({ key: d.key, password: v.password }, v.file);
        root.textContent = da.uploadDone;
      });
      break;
    default:
      take(root, d);
  }
}
async function copyClip(d) {
  if (!d.file) return copy(d.body);

  const url = "/clip/" + d.id;
  const image = /\.(png|jpe?g|gif|webp)$/i.test(d.file);
  const text = /\.(txt|csv|md|json|log)$/i.test(d.file);
  if ((!image && !text) || +d.size > 16777216)
    return copy(location.origin + url);
  if (!navigator.clipboard?.write) throw Error(da.copyError);
  const type = image ? "image/png" : "text/plain";
  const blob = async () => {
    const r = await fetch(url);
    if (!r.ok || +r.headers.get("Content-Length") > 16777216)
      throw Error(da.tooBig);
    if (text) return new Blob([await r.text()], { type });
    const bmp = await createImageBitmap(await r.blob());
    const canvas = document.createElement("canvas");
    canvas.width = bmp.width;
    canvas.height = bmp.height;
    canvas.getContext("2d").drawImage(bmp, 0, 0);
    bmp.close();
    return new Promise((resolve) => canvas.toBlob(resolve));
  };
  try {
    await navigator.clipboard.write([new ClipboardItem({ [type]: blob() })]);
    notify(da.copied);
  } catch {
    throw Error(da.copyError);
  }
}
function calculator() {
  modal(
    "calc",
    `<output>0</output><div class="keypad">${["C", "±", "%", "÷", 7, 8, 9, "×", 4, 5, 6, "−", 1, 2, 3, "+", 0, ",", "⌫", "="].map((k) => `<button>${k}</button>`).join("")}<button>${da.vatPlus}</button><button>${da.vatMinus}</button></div>`,
  );
  let value = "0",
    prev = 0,
    op = "",
    replace = true;
  const operations = {
    "+": (a, b) => a + b,
    "−": (a, b) => a - b,
    "×": (a, b) => a * b,
    "÷": (a, b) => a / b,
  };
  $(".keypad").onclick = (e) => {
    if (e.target.tagName !== "BUTTON") return;
    const k = e.target.textContent,
      n = Number(value);
    if (/^\d$/.test(k)) {
      value =
        replace || value === "0" ? k : value.length < 15 ? value + k : value;
      replace = false;
    } else if (k === ",") {
      if (replace) value = "0";
      if (!value.includes(".")) value += ".";
      replace = false;
    } else if (k === "⌫") {
      value = value.slice(0, -1) || "0";
      if (value === "-") value = "0";
    } else if (k === "C") {
      value = "0";
      prev = 0;
      op = "";
      replace = true;
    } else {
      if (k === "±") value = -n;
      if (k === "%") value = (n / 100) * (["+", "−"].includes(op) ? prev : 1);
      if (k === da.vatPlus) value = n * 1.25;
      if (k === da.vatMinus) value = n / 1.25;
      if (k in operations || k === "=") {
        if (op) value = operations[op](prev, n);
        prev = Number(value);
        op = k === "=" ? "" : k;
      }
      value = String(+Number(value).toPrecision(13));
      replace = true;
    }
    if (!Number.isFinite(+value)) {
      value = "0";
      prev = 0;
      op = "";
      replace = true;
      notify(da.invalid);
    }
    $("output").textContent = value.replace(".", ",");
  };
}
function menu(title, items) {
  modal(
    title,
    `<div class="menu">${items.map(([name, ic, url]) => (url ? `<a href="${url}">${icon(ic)}${da[name]}</a>` : button(name, ic))).join("")}</div>`,
  );
}
function search() {
  if ($("form[role=search]").offsetWidth)
    return $("input[type=search]").focus();
  modal(
    "search",
    `<form action="/search">${field("q", "searchHint", "", 'type="search" maxlength="150"')}${submit("search")}</form>`,
  );
}
async function action(b) {
  const op = b.dataset.do,
    row = b.closest(".row"),
    d = row?.dataset || {},
    id = +(d.id || 0);
  switch (op) {
    case "close":
      return closeDialog();
    case "eye": {
      const input = $("input", b.parentNode);
      input.type = input.type === "password" ? "text" : "password";
      break;
    }
    case "refresh":
      return refresh();
    case "search":
      return search();
    case "profile":
      return menu("profile", [
        ...(admin ? [["admin", "user", "/admin"]] : []),
        ["logout", "logout"],
        ["all", "lock"],
      ]);
    case "more":
      return menu("more", [
        ["shares", "swap", "/shares"],
        ["shortcuts", "grid", "/shortcuts"],
        ["tools", "tool", "/tools"],
        ["profile", "user"],
      ]);
    case "new":
      return menu("new", [
        ["note", "note"],
        ["task", "tasks"],
        ["clip", "clipboard"],
        ["send", "send"],
        ["shortcut", "grid"],
      ]);
    case "note":
      return note(row);
    case "task":
      return task(row, b.closest("[data-list]")?.dataset.list);
    case "pin":
    case "toggle":
      return mutate(op, { id });
    case "invite":
      return invite(b);
    case "list":
      return modal("newList", form(field("title", "name")), (v) =>
        mutate(op, v),
      );
    case "shortcut":
      return shortcut(row);
    case "snippet": {
      modal(
        id ? "snippet" : "newSnippet",
        form(
          field("title", "noteTitle", d.title, 'maxlength="300"') +
            area(d.body),
        ),
        (v) => mutate(op, { ...v, id }),
      );
      return deletion(id, "deleteSnippet");
    }
    case "user":
    case "reset":
    case "limits":
    case "disable":
    case "enable":
    case "logout":
    case "all":
      return account(op, row);
    case "removeFile": {
      const input = $(".drop input");
      input.value = "";
      input.dispatchEvent(new Event("change", { bubbles: true }));
      break;
    }
    case "send":
      return send();
    case "request":
    case "clip":
      return send({ kind: op });
    case "shareClip":
      return send({ clip: id });
    case "snapshot":
      return send({ note: id });
    case "receive":
      return receive();
    case "take":
      modal("receive", '<div id="take"></div>');
      return take($("#take"), d);
    case "revoke":
      return confirmAction(d.kind ? "revoke" : "delete", () =>
        mutate(op, { id }, "share"),
      );
    case "detail":
      return detail(d);
    case "copyLink":
      return copy(shareURL(d.key));
    case "copy":
      return copyClip(d);
    case "toNote": {
      if (!d.file) return mutate("note", { body: d.body });
      if (
        /\.(txt|csv|md|json|log)$/i.test(d.file) &&
        Number(d.size) <= 262144
      ) {
        const r = await fetch("/clip/" + id);
        if (!r.ok) throw Error(da.missing);
        return mutate("note", { title: d.file, body: await r.text() });
      }
      return mutate("note", {
        title: d.file,
        body:
          location.origin +
          "/clip/" +
          id +
          "\n" +
          da.expiresFile +
          " " +
          formatDate(d.expires),
      });
    }
    case "download":
      return saveBlob(new Blob([d.body]), "PocketKit.txt");
    case "viewClip": {
      modal("clip", '<div id="view"></div>');
      const root = $("#view");
      if (!d.file) return showText(root, d.body);
      root.innerHTML = `<p>${esc(d.file)}</p><a href="/clip/${id}">${da.download}</a>`;
      if (/\.(png|jpe?g|gif|webp)$/i.test(d.file)) {
        if (+d.size > 16777216) {
          notify(da.fileTooLarge);
          break;
        }
        const res = await fetch("/clip/" + id);
        if (!res.ok) throw Error(da.missing);
        const url = URL.createObjectURL(await res.blob());
        const img = new Image();
        img.src = url;
        root.prepend(img);
        img.onload = () => URL.revokeObjectURL(url);
      }
      break;
    }
    case "calc":
      return calculator();
    case "qr":
      return modal("qr", form(area(), "new") + '<div class="qr"></div>', (v) =>
        renderQR(v.body, $(".qr")),
      );
  }
}
document.addEventListener("click", (e) => {
  const b = e.target.closest("[data-do]");
  if (b) action(b).catch(report);
});
document.addEventListener("keydown", (e) => {
  if (
    !dialog.open &&
    $(".shell") &&
    (e.metaKey || e.ctrlKey) &&
    e.key.toLowerCase() === "k"
  ) {
    e.preventDefault();
    search();
  }
});
for (const row of $$(".clip[data-file]")) {
  const { file, size } = row.dataset;
  if (!file) continue;
  const label = (action, msg) => {
    const b = $("[data-do=" + action + "]", row);
    b.title = msg;
    b.setAttribute("aria-label", msg);
  };
  const text = /\.(txt|csv|md|json|log)$/i.test(file);
  if (!text || +size > 262144) label("toNote", da.fileNote);
  if ((!text && !/\.(png|jpe?g|gif|webp)$/i.test(file)) || +size > 16777216)
    label("copy", da.copyPrivate);
}
if ($("#public")) guest($("#public"));
if ($("[data-form=auth]"))
  bind($("[data-form=auth]"), async (v) => {
    await api("auth", { op: page, ...v });
    location.assign("/");
  });
if ($(".quick")) {
  const narrow = window.matchMedia("(max-width:560px)");
  const hint = () =>
    ($(".quick input").placeholder = narrow.matches ? da.quickShort : da.quick);
  narrow.addEventListener("change", hint);
  hint();
}
if ($(".quick"))
  bind($(".quick"), async (v) => {
    if (v.kind === "clip") await createItem({ ...v, ttl: 86400 });
    else await api("edit", { op: v.kind, body: v.body });
    refresh();
  });
if ($("#hide-done")) {
  const cb = $("#hide-done");
  cb.checked = localStorage.hideDone === "true";
  cb.onchange = () => {
    localStorage.hideDone = cb.checked;
    document.body.classList.toggle("hide", cb.checked);
  };
  cb.onchange();
}
if ($("#today")) {
  const date = new Date().toLocaleDateString("da-DK", {
    weekday: "long",
    day: "numeric",
    month: "long",
  });
  $("#today").textContent = date[0].toUpperCase() + date.slice(1);
}
for (const el of $$("[data-date]"))
  el.textContent = formatDate(el.dataset.date);
for (const el of $$("[data-day]"))
  if (el.dataset.day)
    el.textContent = new Date(el.dataset.day + "T12:00").toLocaleDateString(
      "da-DK",
      { day: "numeric", month: "short", year: "numeric" },
    );
for (const el of $$("[data-ago]")) {
  const minutes = Math.floor((Date.now() - time(el.dataset.ago)) / 60000);
  el.textContent = new Intl.RelativeTimeFormat("da", {
    numeric: "auto",
    style: "short",
  }).format(
    -Math.floor(minutes / (minutes >= 1440 ? 1440 : minutes >= 60 ? 60 : 1)),
    minutes >= 1440 ? "day" : minutes >= 60 ? "hour" : "minute",
  );
}
for (const el of $$("[data-bytes]")) {
  let size = Number(el.dataset.bytes),
    i = 0;
  while (size >= 1024 && i < 4) {
    i++;
    size /= 1024;
  }
  el.textContent =
    size.toLocaleString("da-DK", { maximumFractionDigits: 1 }) +
    " " +
    ["B", "KiB", "MiB", "GiB", "TiB"][i];
}
if ("serviceWorker" in navigator)
  navigator.serviceWorker.register("/sw.js").catch(() => {});
window.addEventListener("pageshow", (e) => {
  if (e.persisted) refresh();
});
document.addEventListener("visibilitychange", () => {
  if (
    !document.hidden &&
    !dialog.open &&
    ["clipboard", "shares", "tasks"].includes(page) &&
    !$("input:focus")
  )
    refresh();
});
