"""Regenerate every chart/diagram in the Petrel PDF documentation.

All numbers are the real measurements recorded during development
(Dec 2026 dev machine: i3-8130U, 3.7 GB RAM, Linux, rustc 1.99.0).
Run: python3 documentation/assets/make_figures.py
"""
import pathlib

import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.patches import FancyBboxPatch, FancyArrowPatch

OUT = pathlib.Path(__file__).resolve().parent / "charts"
OUT.mkdir(parents=True, exist_ok=True)

TEAL = "#0d9488"
BLUE = "#0284c7"
SKY = "#38bdf8"
SLATE = "#334155"
AMBER = "#f59e0b"
GREEN = "#16a34a"
RED = "#dc2626"

plt.rcParams.update(
    {
        "font.family": "DejaVu Sans",
        "axes.edgecolor": "#475569",
        "axes.labelcolor": SLATE,
        "xtick.color": SLATE,
        "ytick.color": SLATE,
        "text.color": SLATE,
        "figure.facecolor": "white",
        "axes.facecolor": "white",
    }
)


def style_ax(ax, title=None):
    ax.spines["top"].set_visible(False)
    ax.spines["right"].set_visible(False)
    ax.grid(axis="x" if ax.get_subplotspec().is_first_col() else "y", alpha=0.25)
    if title:
        ax.set_title(title, fontsize=11, color="#0f172a", loc="left")


def hbar(filename, labels, values, unit, title, color=TEAL, log=False, xlabel=None):
    fig, ax = plt.subplots(figsize=(8.2, max(2.6, 0.55 * len(labels) + 1.2)))
    y = range(len(labels))
    bars = ax.barh(list(y), values, color=color, height=0.58)
    ax.set_yticks(list(y))
    ax.set_yticklabels(labels, fontsize=9.5)
    ax.invert_yaxis()
    if log:
        ax.set_xscale("log")
    ax.set_xlabel(xlabel or unit, fontsize=10)
    ax.set_title(title, fontsize=12, color="#0f172a", loc="left", pad=12)
    ax.spines["top"].set_visible(False)
    ax.spines["right"].set_visible(False)
    ax.grid(axis="x", alpha=0.25)
    for bar, v in zip(bars, values):
        ax.text(v * 1.04, bar.get_y() + bar.get_height() / 2, f"{v:,.0f}" if v >= 10 else f"{v:.1f}",
                va="center", fontsize=9, color="#0f172a")
    ax.set_xlim(0, max(values) * (8 if log else 1.35))
    fig.tight_layout()
    fig.savefig(OUT / filename, dpi=200, bbox_inches="tight")
    plt.close(fig)


# --- Microbenchmarks (benchmarks crate, --release) -------------------------
hbar(
    "microbenchmarks.png",
    [
        "ipc: batched event delivery",
        "security: authorize flat",
        "ipc: request/response round-trip",
        "ipc: envelope serialize+parse",
        "resources: stats() overhead",
        "runtime: builder construction",
    ],
    [721.5, 755.6, 898.0, 1402.0, 32647.3, 81740.6],
    "ns/op",
    "Microbenchmarks (benchmarks crate, release, log scale)",
    log=True,
)

# --- IPC comparison: baseline (bare IpcBus) vs custom (full Runtime) ---
fig, axes = plt.subplots(1, 2, figsize=(9.0, 3.6))
labels = ["baseline\nbare IpcBus", "custom\nfull Runtime"]
vals = [1058, 1374]
bars = axes[0].bar(labels, vals, color=[SLATE, TEAL], width=0.55)
axes[0].set_ylabel("ns/op")
axes[0].set_title("IPC round-trip latency (median)", fontsize=11, color="#0f172a", loc="left")
for b, v in zip(bars, vals):
    axes[0].text(b.get_x() + b.get_width() / 2, v + 40, f"{v:,}", ha="center", fontsize=10)
axes[0].set_ylim(0, 1750)
axes[0].grid(axis="y", alpha=0.25)
for s in ("top", "right"):
    axes[0].spines[s].set_visible(False)

vals2 = [1174, 119777]
bars = axes[1].bar(labels, vals2, color=[SLATE, TEAL], width=0.55)
axes[1].set_yscale("log")
axes[1].set_ylabel("ns/op (log)")
axes[1].set_title("Startup construction (median, log)", fontsize=11, color="#0f172a", loc="left")
for b, v in zip(bars, vals2):
    axes[1].text(b.get_x() + b.get_width() / 2, v * 1.25, f"{v:,}", ha="center", fontsize=10)
axes[1].grid(axis="y", alpha=0.25)
for s in ("top", "right"):
    axes[1].spines[s].set_visible(False)
fig.suptitle("Comparison engine: baseline vs custom (--compare, quick)", fontsize=12, color="#0f172a", x=0.02, ha="left")
fig.tight_layout(rect=[0, 0, 1, 0.92])
fig.savefig(OUT / "ipc_comparison.png", dpi=200, bbox_inches="tight")
plt.close(fig)

# --- IPC payload scaling -----------------------------------------------------
hbar(
    "ipc_payloads.png",
    ["small (16 B)", "medium (10 KiB)", "large (1 MiB)"],
    [1095.6, 1606.3, 316730.9],
    "ns/op",
    "IPC payload scaling (log scale)",
    color=BLUE,
    log=True,
)

# --- Frontend DOM workloads (headless Chromium) ------------------------------
hbar(
    "frontend_dom.png",
    [
        "dom_create_50k",
        "dom_create_1k",
        "dom_create_10k",
        "large_table_1000_rows",
        "canvas_10000_rects",
        "js_compute (sieve+JSON)",
        "dom_updates_10k",
        "svg_2000_nodes",
    ],
    [2052.3, 198.8, 146.6, 141.4, 97.0, 50.8, 42.8, 40.9],
    "ms",
    "Frontend DOM workloads (headless Chromium, ms)",
    color=SKY,
)

# --- Memory footprint ---------------------------------------------------------
hbar(
    "memory_footprint.png",
    ["initial RSS", "endurance RSS", "peak RSS (VmHWM)", "virtual size"],
    [14872576 / 1048576, 16195584 / 1048576, 48234496 / 1048576, 386883584 / 1048576],
    "MiB",
    "Memory footprint of the bench process (MiB)",
    color=TEAL,
)

# --- Network highlights --------------------------------------------------------
fig, axes = plt.subplots(1, 2, figsize=(9.0, 3.4))
net_labels = ["loopback HTTP\nlatency (µs)", "TCP echo\nthroughput (MiB/s)", "concurrent HTTP\n(ops/s)"]
net_vals = [117.9, 721.8, 12002.1]
colors = [BLUE, TEAL, SLATE]
for ax, title, idxs in [
    (axes[0], "loopback HTTP latency (µs)", [0]),
    (axes[1], "throughput (per-unit bars)", [1, 2]),
]:
    ax.grid(axis="y", alpha=0.25)
    for s in ("top", "right"):
        ax.spines[s].set_visible(False)
    ax.set_title(title, fontsize=10.5, color="#0f172a", loc="left")
    for j, idx in enumerate(idxs):
        bar = ax.bar([net_labels[idx]], [net_vals[idx]], color=colors[idx], width=0.5)
        ax.text(0, net_vals[idx] * 1.06, f"{net_vals[idx]:,.0f}", ha="center", fontsize=10)
        ax.set_ylim(0, net_vals[idx] * 1.35)
    if idxs == [1, 2]:
        ax.set_ylim(0, 14000)
fig.suptitle("Network highlights (loopback, quick scale)", fontsize=12, color="#0f172a", x=0.02, ha="left")
fig.tight_layout(rect=[0, 0, 1, 0.88])
fig.savefig(OUT / "network_highlights.png", dpi=200, bbox_inches="tight")
plt.close(fig)


# =====================================================================
# Diagrams (matplotlib patches)
# =====================================================================
def box(ax, x, y, w, h, text, face, edge="#0f766e", textcolor="white", fontsize=10.5, weight="bold"):
    patch = FancyBboxPatch(
        (x, y), w, h, boxstyle="round,pad=0.02,rounding_size=0.12",
        facecolor=face, edgecolor=edge, linewidth=1.4,
    )
    ax.add_patch(patch)
    ax.text(x + w / 2, y + h / 2, text, ha="center", va="center",
            fontsize=fontsize, color=textcolor, weight=weight, linespacing=1.35)


def arrow(ax, x1, y1, x2, y2, color=SLATE, style="-|>", lw=1.8, ls="-"):
    ax.add_patch(FancyArrowPatch((x1, y1), (x2, y2), arrowstyle=style,
                                 mutation_scale=16, color=color, linewidth=lw, linestyle=ls,
                                 shrinkA=2, shrinkB=2))


def new_canvas(w, h):
    fig, ax = plt.subplots(figsize=(w, h))
    ax.set_xlim(0, 100)
    ax.set_ylim(0, 100)
    ax.axis("off")
    return fig, ax


# --- Architecture diagram -----------------------------------------------------
fig, ax = new_canvas(11, 6.4)
ax.set_title("Petrel architecture: frontend to native OS", fontsize=13, color="#0f172a", loc="left", pad=10)
box(ax, 2, 82, 26, 13, "HTML / JS / TS app\n(@petrel/js)", BLUE)
box(ax, 37, 82, 26, 13, "Bridge script\nwindow.__petrel__", "#0369a1")
box(ax, 72, 82, 26, 13, "petrel-ipc bus\nACL check + dispatch", TEAL)
arrow(ax, 28, 88, 37, 88)
arrow(ax, 63, 88, 72, 88)
box(ax, 37, 60, 26, 13, "petrel-runtime\nBuilder · Runtime · loop", "#0f766e")
arrow(ax, 85, 82, 62, 74)
box(ax, 72, 60, 26, 13, "app commands\n(runtime.on)", "#115e59")
arrow(ax, 63, 66, 72, 66)
box(ax, 2, 60, 26, 13, "plugin registry\n(init order, gating)", "#134e4a")
box(ax, 37, 38, 26, 13, "petrel-window-manager\n(tao windows)", "#155e75")
box(ax, 72, 38, 26, 13, "petrel-rendering\n(wry WebViews)", "#155e75")
arrow(ax, 55, 60, 50, 51)
arrow(ax, 80, 60, 85, 51)
box(ax, 2, 38, 26, 13, "security · resources\nplugins · process", "#334155")
box(ax, 20, 14, 60, 13, "OS: WebView2 / WebKitGTK / WKWebView  +  native windows", "#0b1220")
arrow(ax, 50, 38, 50, 27)
arrow(ax, 85, 38, 70, 27)
ax.text(85, 96.5, "invoke(command, payload)", fontsize=9, color=SLATE, ha="center")
ax.text(31, 55, "events → frontend", fontsize=8.5, color=SLATE, ha="center", rotation=38)
fig.tight_layout()
fig.savefig(OUT / "architecture.png", dpi=200, bbox_inches="tight")
plt.close(fig)

# --- Startup sequence ----------------------------------------------------------
fig, ax = new_canvas(8.5, 10.5)
ax.set_title("Startup path (Builder::build \u2192 run loop)", fontsize=13, color="#0f172a", loc="left", pad=10)
steps = [
    ("1  Builder::build()", BLUE),
    ("2  Detect hardware  (or take explicit profile)", BLUE),
    ("3  Load capabilities  (petrel.toml / builder)", TEAL),
    ("4  Register core commands  (trusted, compiled in)", TEAL),
    ("5  Register + order + initialize plugins", "#115e59"),
    ("6  Expose plugin commands only if authorized", "#115e59"),
    ("7  create_window(): tao window + wry WebView + bridge", "#155e75"),
    ("8  run(): event loop \u00b7 drain window:create queue \u00b7 tick()", "#0f766e"),
    ("9  Shutdown: plugin cleanup \u00b7 persist state \u00b7 exit code", SLATE),
]
box_h, gap, top = 7.5, 1.8, 92.0
positions = []
y_top = top
for text, color in steps:
    y = y_top - box_h
    positions.append(y)
    box(ax, 18, y, 64, box_h, text, color, fontsize=10.5, weight="normal")
    y_top = y - gap
for i in range(len(positions) - 1):
    arrow(ax, 50, positions[i], 50, positions[i + 1] + box_h, lw=1.8)
fig.tight_layout()
fig.savefig(OUT / "startup_flow.png", dpi=200, bbox_inches="tight")
plt.close(fig)

# --- IPC flow -------------------------------------------------------------------
fig, ax = new_canvas(11, 5.8)
ax.set_title("IPC request/response flow (invoke)", fontsize=13, color="#0f172a", loc="left", pad=10)
box(ax, 1, 68, 17, 15, "Page JS\ninvoke()", BLUE, fontsize=10)
box(ax, 23, 68, 19, 15, "Bridge\npostMessage", "#0369a1", fontsize=10)
box(ax, 47, 68, 19, 15, "handle_inbound\nparse JSON", TEAL, fontsize=10)
box(ax, 71, 68, 27, 15, "AclChecker\ncapability?", "#b45309", fontsize=10)
arrow(ax, 18, 75, 23, 75)
arrow(ax, 42, 75, 47, 75)
arrow(ax, 66, 75, 71, 75)
box(ax, 71, 42, 27, 15, "Rust handler\n(command / plugin)", "#115e59", fontsize=10)
arrow(ax, 84, 68, 84, 57)
box(ax, 47, 42, 19, 15, "IpcResponse\nkind: Ok / Err", "#134e4a", fontsize=10)
arrow(ax, 71, 49, 66, 49)
box(ax, 23, 42, 19, 15, "__petrel_resolve__\n(JSON.parse)", "#155e75", fontsize=10)
arrow(ax, 47, 49, 42, 49)
box(ax, 1, 42, 17, 15, "Promise\nsettles", BLUE, fontsize=10)
arrow(ax, 23, 49, 18, 49)
box(ax, 47, 14, 19, 13, "denied / unknown\n→ Err response", RED, fontsize=9.5)
arrow(ax, 78, 68, 62, 27, color=RED, ls="--")
ax.text(84, 86, "local commands trusted", fontsize=9, color=SLATE, ha="center")
fig.tight_layout()
fig.savefig(OUT / "ipc_flow.png", dpi=200, bbox_inches="tight")
plt.close(fig)

# --- Plugin lifecycle -------------------------------------------------------------
fig, ax = new_canvas(11, 4.6)
ax.set_title("Plugin lifecycle (registry)", fontsize=13, color="#0f172a", loc="left", pad=10)
stages = [
    ("Register", BLUE),
    ("Resolve\ndependencies", "#0369a1"),
    ("Initialize\n(ctx + config)", TEAL),
    ("Expose commands\nonly if authorized", "#0f766e"),
    ("Cleanup once\nat shutdown", SLATE),
]
x = 1.5
for text, color in stages:
    box(ax, x, 58, 17.5, 20, text, color, fontsize=10.5)
    if x < 75:
        arrow(ax, x + 17.5, 68, x + 20.5, 68)
    x += 20.5
ax.text(50, 44, "missing dependency → UnmetDependencies error on the dependent plugin\n"
                "unauthorized command → bus ACL denies dispatch (plugin never sees it)",
        ha="center", fontsize=10, color=RED)
fig.tight_layout()
fig.savefig(OUT / "plugin_lifecycle.png", dpi=200, bbox_inches="tight")
plt.close(fig)

print("figures written to", OUT)
for p in sorted(OUT.iterdir()):
    print(" ", p.name)
