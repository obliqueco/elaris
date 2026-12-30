// PDF.js reads a suggested filename only from requests it makes itself, and Ladybird hands it the response instead.
function suggestedFilename(header) {
  const params = {};
  for (const [, name, quoted, token] of `;${header ?? ""}`.matchAll(/;\s*([\w*-]+)\s*=\s*(?:"((?:\\.|[^"\\])*)"?|([^;]*))/g)) {
    params[name.toLowerCase()] ??= quoted?.replace(/\\(.)/g, "$1") ?? token.trim();
  }
  const decode = (bytes, charset) => {
    try {
      return new TextDecoder(charset, { fatal: true }).decode(Uint8Array.from(bytes, char => char.charCodeAt(0)));
    } catch {
      return null;
    }
  };
  const [, charset, encoded] = /^([^']*)'[^']*'(.*)$/.exec(params["filename*"]) ?? [];
  const bytes = encoded?.replace(/%([\da-f]{2})/gi, (_, hex) => String.fromCharCode(parseInt(hex, 16)));
  const plain = params.filename;
  const name = (bytes && decode(bytes, charset)) || (plain && (decode(plain, "utf-8") ?? plain));
  return isPdfFile(name) ? name : null;
}
document.addEventListener("ladybirdpdf", ({ detail: response }) => {
  PDFViewerApplication._contentDispositionFilename = suggestedFilename(response.headers.get("Content-Disposition"));
}, { once: true });

PDFViewerApplication.initializedPromise.then(() => {
  const { eventBus, pdfViewer } = PDFViewerApplication;
  const byId = id => document.getElementById(id);
  const left = byId("toolbarViewerLeft");
  const middle = byId("toolbarViewerMiddle");
  const right = byId("toolbarViewerRight");
  const editors = byId("editorModeButtons");

  function button(id, label, click) {
    const control = document.createElement("button");
    control.id = id;
    control.type = "button";
    control.className = "toolbarButton";
    control.setAttribute("aria-label", label);
    control.title = label;
    control.addEventListener("click", click);
    return control;
  }

  const name = document.createElement("bdi");
  name.id = "pdfName";
  left.append(name);
  function updateName() {
    name.textContent = name.title = PDFViewerApplication._docFilename;
  }
  eventBus.on("metadataloaded", updateName);
  const desktop = !PDFViewerApplication.isViewerEmbedded && matchMedia("(min-width: 960px)").matches;
  if (desktop) {
    AppOptions.set("sidebarViewOnLoad", SidebarView.THUMBS);
  }
  eventBus.on("documentinit", () => {
    updateName();
    if (desktop && pdfViewer.currentScaleValue === "auto" && pdfViewer.currentScale > 1) {
      pdfViewer.currentScaleValue = "1";
      if (!location.hash && pdfViewer.currentPageNumber === 1) pdfViewer.container.scrollTop = 0;
    }
  });

  const navigation = byId("numPages").parentElement;
  navigation.prepend(byId("previous"));
  navigation.append(byId("next"));
  middle.prepend(navigation);
  byId("zoomInButton").before(byId("scaleSelectContainer"));
  const fit = button("fitWidth", "Fit to width", () => {
    pdfViewer.currentScaleValue = pdfViewer.currentScaleValue === "page-width" ? "page-actual" : "page-width";
  });
  middle.append(fit);
  eventBus.on("scalechanging", () => {
    fit.setAttribute("aria-pressed", pdfViewer.currentScaleValue === "page-width");
  });
  right.prepend(byId("viewFindButton").parentElement);

  const markup = button("markup", "Markup", () => setMarkup(markup.ariaExpanded !== "true"));
  markup.append("Markup");
  markup.setAttribute("aria-controls", editors.id);
  markup.ariaExpanded = "false";
  editors.before(markup);
  const done = button("finishMarkup", "Done", () => {
    setMarkup(false);
    markup.focus();
  });
  done.textContent = "Done";
  function setMarkup(open) {
    markup.ariaExpanded = String(open);
    options.ariaExpanded = "false";
    if (!open && pdfViewer.annotationEditorMode > AnnotationEditorType.NONE) {
      pdfViewer.annotationEditorMode = { mode: AnnotationEditorType.NONE };
    }
  }
  eventBus.on("annotationeditormodechanged", ({ mode }) => {
    if (mode > AnnotationEditorType.NONE) setMarkup(true);
  });
  const undo = button("pdfUndo", "Undo", () => eventBus.dispatch("editingaction", { source: undo, name: "undo" }));
  const redo = button("pdfRedo", "Redo", () => eventBus.dispatch("editingaction", { source: redo, name: "redo" }));
  undo.disabled = redo.disabled = true;
  eventBus.on("editingstateschanged", ({ details }) => {
    if ("hasSomethingToUndo" in details) undo.disabled = !details.hasSomethingToUndo;
    if ("hasSomethingToRedo" in details) redo.disabled = !details.hasSomethingToRedo;
  });
  const options = button("highlightOptions", "Highlight settings", () => {
    options.ariaExpanded = String(options.ariaExpanded !== "true");
  });
  options.ariaExpanded = "false";
  options.setAttribute("aria-controls", "editorHighlightParamsToolbar");
  editors.append(byId("editorHighlightColorPicker"), options, undo, redo, done);

  const icons = {
    viewsManagerToggleButton: "M6 4h12q3 0 3 3v10q0 3-3 3H6q-3 0-3-3V7q0-3 3-3M9 4v16",
    previous: "M6 15l6-6 6 6",
    next: "M6 9l6 6 6-6",
    zoomOutButton: "M5 12h14",
    zoomInButton: "M5 12h14M12 5v14",
    fitWidth: "M2.5 4v16M21.5 4v16M6 12h12M9.5 8.5 6 12l3.5 3.5M14.5 8.5 18 12l-3.5 3.5",
    viewFindButton: "M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 1 1 15 0M16 16l5 5",
    markup: "M3.4 15.5 15.6 3.3a2.3 2.3 0 0 1 3.3 0l1.6 1.6a2.3 2.3 0 0 1 0 3.3L8.3 20.4l-5.9 1 1-5.9ZM13.5 5.4l4.9 4.9M13 21h8",
    printButton: "M6 8V3h12v5M6 17H4a2 2 0 0 1-2-2v-5a2 2 0 0 1 2-2h16a2 2 0 0 1 2 2v5a2 2 0 0 1-2 2h-2M6 14h12v7H6zM17.5 11h.5",
    downloadButton: "M12 2.5v12.8m-5-5 5 5 5-5M3.5 15v3.5a2 2 0 0 0 2 2h13a2 2 0 0 0 2-2V15",
    secondaryToolbarToggleButton: "M4 12h.1M12 12h.1M20 12h.1",
    pdfUndo: "M8 5 3 10l5 5M4 10h10a6 6 0 0 1 6 6v2",
    pdfRedo: "M16 5l5 5-5 5m4-5H10a6 6 0 0 0-6 6v2",
    highlightOptions: "M6 9l6 6 6-6",
  };
  for (const [id, path] of Object.entries(icons)) {
    byId(id).insertAdjacentHTML("afterbegin", `<svg aria-hidden="true" viewBox="0 0 24 24"><path d="${path}"/></svg>`);
  }
});
