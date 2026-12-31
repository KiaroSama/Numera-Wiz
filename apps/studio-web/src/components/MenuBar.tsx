"use client";

import React, { useEffect, useRef, useState } from "react";
import { ChevronRight } from "lucide-react";
import { LABEL_COLORS } from "@/lib/presets";
import { setViewportRect } from "@/lib/ipc";
import { useStudio } from "@/lib/store";

interface MenuItemDef {
  kind?: "separator" | "item";
  label?: string;
  shortcut?: string;
  checked?: boolean;
  disabled?: boolean;
  action?: () => void;
  submenu?: Array<MenuItemDef>;
}

interface MenuDef {
  id: string;
  label: string;
  items: Array<MenuItemDef>;
}

export function MenuBar() {
  const s = useStudio();
  const [openMenu, setOpenMenu] = useState<string | null>(null);
  const [openSub, setOpenSub] = useState<string | null>(null);
  const barRef = useRef<HTMLDivElement | null>(null);

  // Hide the native HWND_TOP DX12 child while any dropdown menu is open so menus stay visible.
  useEffect(() => {
    if (!s.gpuStatus.active) {
      return;
    }
    if (openMenu !== null) {
      void setViewportRect(0, 0, 0, 0);
    } else {
      window.dispatchEvent(new Event("resize"));
    }
  }, [openMenu, s.gpuStatus.active]);

  useEffect(() => {
    const onPointerDown = (e: MouseEvent) => {
      if (barRef.current && !e.composedPath().includes(barRef.current)) {
        setOpenMenu(null);
        setOpenSub(null);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpenMenu(null);
        setOpenSub(null);
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKey);
    };
  }, []);

  const closeAll = () => {
    setOpenMenu(null);
    setOpenSub(null);
  };

  const menus: Array<MenuDef> = [
    {
      id: "file",
      label: "File",
      items: [
        { label: "New Project…", shortcut: "Ctrl+Alt+N", action: () => s.setDialog("new_project") },
        { label: "New Sequence…", shortcut: "Ctrl+N", action: () => s.setDialog("new_sequence") },
        { label: "Open Demo Project", action: () => s.setStatus("Demo project ready") },
        { kind: "separator" },
        { label: "Import Media…", shortcut: "Ctrl+I", action: () => s.setMode("import") },
        { label: "Save", shortcut: "Ctrl+S", action: s.markSaved },
        { label: "Project Manager…", action: () => s.setDialog("project_manager") },
        { kind: "separator" },
        { label: "Export Media…", shortcut: "Ctrl+M", action: () => s.setMode("export") },
        { label: "Export Frame…", action: () => s.setDialog("export_frame") },
        {
          label: "Project Settings",
          submenu: [
            { label: "General…", action: () => s.setDialog("project_settings") },
            { label: "GPU Acceleration…", action: () => s.setDialog("preferences") },
          ],
        },
        { kind: "separator" },
        { label: "Exit", action: s.requestExit },
      ],
    },
    {
      id: "edit",
      label: "Edit",
      items: [
        { label: "Undo", shortcut: "Ctrl+Z", disabled: !s.canUndo, action: s.undo },
        { label: "Redo", shortcut: "Ctrl+Shift+Z", disabled: !s.canRedo, action: s.redo },
        { kind: "separator" },
        { label: "Add Edit at Playhead", shortcut: "Ctrl+K", action: s.splitAtPlayhead },
        { label: "Duplicate Clip", action: s.duplicateSelectedClip },
        { label: "Delete Selected Clip", shortcut: "Del", action: s.deleteSelectedClip },
        { label: "Find…", shortcut: "Ctrl+F", action: () => s.setDialog("find") },
        { kind: "separator" },
        {
          label: "Label",
          submenu: LABEL_COLORS.map((l) => ({
            label: l.name,
            action: () => s.setSelectedClipLabel(l.hex),
          })),
        },
        { kind: "separator" },
        {
          label: "Keyboard Shortcuts…",
          shortcut: "Ctrl+Alt+K",
          action: () => s.setDialog("shortcuts"),
        },
        { label: "Preferences…", shortcut: "Ctrl+,", action: () => s.setDialog("preferences") },
      ],
    },
    {
      id: "clip",
      label: "Clip",
      items: [
        {
          label: "Speed / Duration…",
          shortcut: "Ctrl+R",
          action: () => s.setDialog("speed_duration"),
        },
        { label: "Audio Gain…", shortcut: "G", action: () => s.setDialog("audio_gain") },
        { label: "Audio Channels…", action: () => s.setDialog("audio_channels") },
        { kind: "separator" },
        { label: "Paste Attributes…", action: () => s.setDialog("paste_attributes") },
        { label: "Remove Attributes…", action: () => s.setDialog("remove_attributes") },
      ],
    },
    {
      id: "sequence",
      label: "Sequence",
      items: [
        { label: "Sequence Settings…", action: () => s.setDialog("sequence_settings") },
        { label: "Add Edit", action: s.splitAtPlayhead },
        { kind: "separator" },
        { label: "Add Tracks…", action: () => s.setDialog("add_tracks") },
        { label: "Delete Empty Tracks", action: s.deleteEmptyTracks },
        { kind: "separator" },
        {
          label: "Snap in Timeline",
          shortcut: "S",
          checked: s.snapEnabled,
          action: () => s.setSnapEnabled((v) => !v),
        },
        {
          label: "Linked Selection",
          checked: s.linkedSelection,
          action: () => s.setLinkedSelection((v) => !v),
        },
      ],
    },
    {
      id: "markers",
      label: "Markers",
      items: [
        { label: "Add Comment Marker", shortcut: "M", action: () => s.addMarker("Comment") },
        { label: "Add Chapter Marker", action: () => s.addMarker("Chapter", "Chapter") },
        { label: "Edit Marker…", action: () => s.setDialog("edit_marker") },
        { kind: "separator" },
        { label: "Mark In", shortcut: "I", action: () => s.setInFrame(s.playheadFrame) },
        { label: "Mark Out", shortcut: "O", action: () => s.setOutFrame(s.playheadFrame) },
        {
          label: "Clear In and Out",
          action: () => {
            s.setInFrame(null);
            s.setOutFrame(null);
          },
        },
      ],
    },
    {
      id: "graphics",
      label: "Graphics",
      items: [
        { label: "New Text Layer", action: () => s.addLayer("text") },
        { label: "New Rectangle", action: () => s.addLayer("rectangle") },
        { label: "New Ellipse", action: () => s.addLayer("ellipse") },
        { label: "New Polygon", action: () => s.addLayer("polygon") },
        { kind: "separator" },
        { label: "Add Caption Segment", action: s.addCaptionAtPlayhead },
        { label: "Create Captions from Transcript", action: s.captionsFromTranscript },
      ],
    },
    {
      id: "view",
      label: "View",
      items: [
        {
          label: "Show Rulers",
          checked: s.prefs.showRulers,
          action: () => s.updatePrefs({ showRulers: !s.prefs.showRulers }),
        },
        {
          label: "Show Guides",
          checked: s.prefs.showGuides,
          action: () => s.updatePrefs({ showGuides: !s.prefs.showGuides }),
        },
        {
          label: "Snap to Guides",
          checked: s.prefs.snapToGuides,
          action: () => s.updatePrefs({ snapToGuides: !s.prefs.snapToGuides }),
        },
        {
          label: "Safe Margins",
          checked: s.prefs.safeMargins,
          action: () => s.updatePrefs({ safeMargins: !s.prefs.safeMargins }),
        },
        { kind: "separator" },
        { label: "Add Horizontal Guide", action: () => s.addGuide("h") },
        { label: "Add Vertical Guide", action: () => s.addGuide("v") },
        { label: "Clear Guides", action: s.clearGuides },
      ],
    },
    {
      id: "window",
      label: "Window",
      items: [
        { label: "Editing Workspace", action: () => s.setWorkspace("editing") },
        { label: "Color Workspace", action: () => s.setWorkspace("color") },
        { label: "Audio Workspace", action: () => s.setWorkspace("audio") },
        { label: "Captions Workspace", action: () => s.setWorkspace("captions") },
        { label: "Effects Workspace", action: () => s.setWorkspace("effects") },
        { kind: "separator" },
        { label: "Program Monitor", action: () => s.setMidTopTab("program") },
        { label: "Video Scopes", action: () => s.setMidTopTab("scopes") },
        { label: "Color Grading", action: () => s.setRightTopTab("color") },
        { label: "Essential Graphics", action: () => s.setRightTopTab("graphics") },
        { label: "Audio Clip Mixer", action: () => s.setLeftTopTab("audio_mixer") },
      ],
    },
    {
      id: "help",
      label: "Help",
      items: [
        {
          label: "Command Palette…",
          shortcut: "Ctrl+K",
          action: () => s.setDialog("command_palette"),
        },
        { label: "System Report…", action: () => s.setDialog("system_report") },
        { kind: "separator" },
        { label: "Donate…", action: () => s.setDialog("donate") },
        { label: "About Numera Wiz…", action: () => s.setDialog("about") },
      ],
    },
  ];

  const renderItems = (items: Array<MenuItemDef>, depth = 0) => (
    <div
      role="menu"
      className="nw-panel absolute z-50 min-w-[228px] rounded-md border py-1 shadow-2xl"
      style={{
        backgroundColor: "var(--nw-surface-2)",
        borderColor: "var(--nw-border)",
        top: depth === 0 ? "100%" : 0,
        left: depth === 0 ? 0 : "100%",
      }}
    >
      {items.map((item, idx) => {
        if (item.kind === "separator") {
          return (
            <div
              key={`sep-${depth}-${idx}`}
              role="separator"
              className="my-1 border-t"
              style={{ borderColor: "var(--nw-border)" }}
            />
          );
        }
        const label = item.label ?? "";
        const subKey = `${depth}-${label}`;
        const hasSub = Boolean(item.submenu && item.submenu.length > 0);
        return (
          <div
            key={subKey}
            className="relative"
            onMouseEnter={() => {
              if (hasSub) {
                setOpenSub(subKey);
              } else if (depth === 0) {
                setOpenSub(null);
              }
            }}
          >
            <button
              type="button"
              role="menuitem"
              disabled={item.disabled}
              className="nw-menuitem flex w-full cursor-pointer items-center justify-between gap-4 px-3 py-1.5 text-left text-[13px] transition-colors hover:bg-[var(--nw-hover)] disabled:cursor-not-allowed disabled:opacity-40"
              style={{ color: "var(--nw-text)" }}
              onClick={() => {
                if (hasSub) {
                  setOpenSub((cur) => (cur === subKey ? null : subKey));
                  return;
                }
                closeAll();
                item.action?.();
              }}
            >
              <span className="flex items-center gap-2">
                <span className="inline-block w-3 text-center text-[11px]">
                  {item.checked ? "✓" : ""}
                </span>
                <span>{label}</span>
              </span>
              <span
                className="flex items-center gap-1 text-[11px]"
                style={{ color: "var(--nw-muted)" }}
              >
                {item.shortcut ?? null}
                {hasSub ? <ChevronRight className="h-3.5 w-3.5" /> : null}
              </span>
            </button>
            {hasSub && openSub === subKey && item.submenu
              ? renderItems(item.submenu, depth + 1)
              : null}
          </div>
        );
      })}
    </div>
  );

  return (
    <div
      ref={barRef}
      role="menubar"
      aria-label="Application menu"
      className="flex items-center gap-0.5"
    >
      {menus.map((menu) => {
        const isOpen = openMenu === menu.id;
        return (
          <div key={menu.id} className="relative">
            <button
              type="button"
              role="menuitem"
              aria-haspopup="menu"
              aria-expanded={isOpen}
              className="cursor-pointer rounded px-2 py-1 text-[13px] transition-colors hover:bg-[var(--nw-hover)]"
              style={{
                color: isOpen ? "var(--nw-text)" : "var(--nw-muted)",
                backgroundColor: isOpen ? "var(--nw-hover)" : "transparent",
              }}
              onClick={() => {
                setOpenMenu(isOpen ? null : menu.id);
                setOpenSub(null);
              }}
              onMouseEnter={() => {
                if (openMenu !== null && openMenu !== menu.id) {
                  setOpenMenu(menu.id);
                  setOpenSub(null);
                }
              }}
            >
              {menu.label}
            </button>
            {isOpen ? renderItems(menu.items) : null}
          </div>
        );
      })}
    </div>
  );
}
