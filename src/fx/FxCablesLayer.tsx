import React from 'react';
import { ICON_ANCHOR, type IconPos } from '../components/DesktopIcon';
import { fxStore, useFxStore } from './fxPresetStore';
import { fxIconId } from './DesktopFxPresets';

// FX cables: which playlist wears which FX preset. Drawn apart from the
// play-order wires (WiresLayer) on purpose — those say "this plays next", these
// say "this sounds like this" — so they look different: dashed white, leaving
// the FX icon's jack and dropping onto a diamond socket on TOP of the playlist
// icon (the play-order jacks are on the sides).
//
// Drag from an FX icon's jack onto a playlist to link it (a playlist takes one
// preset; a new cable replaces the old). Click a cable to cut it.
// Same z-layer and pointer rules as WiresLayer: the SVG ignores the pointer
// except its jacks and cable hit-strips, so icons stay draggable underneath.

interface Point { x: number; y: number; }

interface Props {
  positions: Record<string, IconPos>;
  /** Playlists currently on the desktop. */
  playlistIds: string[];
}

const anchorOf = (p: IconPos): Point => ({ x: p.x + ICON_ANCHOR.dx, y: p.y + ICON_ANCHOR.dy });
// FX jack: right edge of the FX icon. Socket: top edge of the playlist icon.
const fxJack = (a: Point): Point => ({ x: a.x + 30, y: a.y });
const socketOf = (a: Point): Point => ({ x: a.x, y: a.y - 31 });

// Leaves the jack to the right, arrives at the socket from above.
function cable(a: Point, b: Point): string {
  const off = Math.max(36, Math.hypot(b.x - a.x, b.y - a.y) * 0.35);
  return `M ${a.x} ${a.y} C ${a.x + off} ${a.y}, ${b.x} ${b.y - off}, ${b.x} ${b.y}`;
}
function cableMid(a: Point, b: Point): Point {
  const off = Math.max(36, Math.hypot(b.x - a.x, b.y - a.y) * 0.35);
  const c1 = { x: a.x + off, y: a.y };
  const c2 = { x: b.x, y: b.y - off };
  return {
    x: 0.125 * a.x + 0.375 * c1.x + 0.375 * c2.x + 0.125 * b.x,
    y: 0.125 * a.y + 0.375 * c1.y + 0.375 * c2.y + 0.125 * b.y,
  };
}
const diamond = (c: Point, r: number) => `M ${c.x} ${c.y - r} L ${c.x + r} ${c.y} L ${c.x} ${c.y + r} L ${c.x - r} ${c.y} Z`;

export const FxCablesLayer: React.FC<Props> = ({ positions, playlistIds }: Props) => {
  const { presets, links, active } = useFxStore();
  const svgRef = React.useRef<SVGSVGElement | null>(null);
  const [drag, setDrag] = React.useState<{ presetId: string; cursor: Point } | null>(null);
  const dragRef = React.useRef(drag);
  dragRef.current = drag;

  const anchor = React.useCallback((id: string): Point | null => {
    const p = positions[id];
    return p ? anchorOf(p) : null;
  }, [positions]);

  // Screen → SVG units through getScreenCTM: the desktop is zoomed, and plain
  // rect math drifts under zoom (memory: zoom-svg-overlays).
  const localPoint = (e: PointerEvent | React.PointerEvent): Point => {
    const svg = svgRef.current!;
    const ctm = svg.getScreenCTM();
    if (!ctm) {
      const o = svg.getBoundingClientRect();
      return { x: e.clientX - o.left, y: e.clientY - o.top };
    }
    const pt = svg.createSVGPoint();
    pt.x = e.clientX;
    pt.y = e.clientY;
    const p = pt.matrixTransform(ctm.inverse());
    return { x: p.x, y: p.y };
  };

  const playlistNear = React.useCallback((p: Point): string | null => {
    let best: string | null = null;
    let bestD = 46;
    for (const id of playlistIds) {
      const a = anchor(`playlist:${id}`);
      if (!a) continue;
      const d = Math.hypot(a.x - p.x, a.y - p.y);
      if (d < bestD) { bestD = d; best = id; }
    }
    return best;
  }, [playlistIds, anchor]);

  React.useEffect(() => {
    if (!drag) return;
    const onMove = (e: PointerEvent) => {
      const cur = dragRef.current;
      if (cur) setDrag({ presetId: cur.presetId, cursor: localPoint(e) });
    };
    const onUp = (e: PointerEvent) => {
      const cur = dragRef.current;
      if (cur) {
        const target = playlistNear(localPoint(e));
        if (target) fxStore.link(target, cur.presetId);
      }
      setDrag(null);
    };
    window.addEventListener('pointermove', onMove);
    window.addEventListener('pointerup', onUp);
    return () => {
      window.removeEventListener('pointermove', onMove);
      window.removeEventListener('pointerup', onUp);
    };
  }, [drag, playlistNear]);

  if (presets.length === 0) return null;

  const live = new Set(playlistIds);
  const presetIds = new Set(presets.map((p) => p.id));
  const cables = Object.entries(links).filter(([pl, pr]) => live.has(pl) && presetIds.has(pr));
  const target = drag ? playlistNear(drag.cursor) : null;

  return (
    <svg ref={svgRef} className="absolute inset-0 z-[2] w-full h-full" style={{ pointerEvents: 'none' }}>
      <style>{`
        .fxc-cable { stroke: var(--brutal-white, #fff); stroke-width: 1.5; stroke-dasharray: 6 4; fill: none; opacity: .75; transition: stroke-width .12s, opacity .12s; }
        .fxc-on .fxc-cable { stroke: var(--brutal-neon); opacity: 1; animation: fxc-flow 1.2s linear infinite; }
        .fxc-wire:hover .fxc-cable { stroke-width: 3; opacity: 1; }
        .fxc-cut { opacity: 0; transition: opacity .12s; }
        .fxc-wire:hover .fxc-cut { opacity: 1; }
        .fxc-jack { opacity: .6; cursor: crosshair; }
        .fxc-jack:hover { opacity: 1; }
        .fxc-rubber { animation: fxc-flow .6s linear infinite; }
        @keyframes fxc-flow { to { stroke-dashoffset: -20; } }
        @media (prefers-reduced-motion: reduce) { .fxc-on .fxc-cable, .fxc-rubber { animation: none; } }
      `}</style>

      {cables.map(([playlistId, presetId]) => {
        const af = anchor(fxIconId(presetId));
        const bt = anchor(`playlist:${playlistId}`);
        if (!af || !bt) return null;
        const a = fxJack(af);
        const b = socketOf(bt);
        const d = cable(a, b);
        const mid = cableMid(a, b);
        const on = active?.via === 'playlist' && active.playlistId === playlistId;
        return (
          <g key={`${presetId}->${playlistId}`} className={`fxc-wire ${on ? 'fxc-on' : ''}`}>
            <path className="fxc-cable" d={d} strokeLinecap="round" />
            <path
              d={d}
              fill="none"
              stroke="transparent"
              strokeWidth={14}
              style={{ pointerEvents: 'stroke', cursor: 'pointer' }}
              onClick={() => fxStore.unlink(playlistId)}
            >
              <title>FX CABLE — CLICK TO CUT</title>
            </path>
            <g className="fxc-cut" style={{ pointerEvents: 'none' }}>
              <circle cx={mid.x} cy={mid.y} r={8} fill="var(--brutal-black)" stroke="var(--brutal-white, #fff)" strokeWidth={1.5} />
              <path d={`M ${mid.x - 3} ${mid.y - 3} L ${mid.x + 3} ${mid.y + 3} M ${mid.x + 3} ${mid.y - 3} L ${mid.x - 3} ${mid.y + 3}`} stroke="var(--brutal-white, #fff)" strokeWidth={1.5} strokeLinecap="round" />
            </g>
          </g>
        );
      })}

      {/* Sockets on playlists that wear a preset (and on every playlist while
          dragging, so it's clear where an FX cable can land). */}
      {playlistIds.map((id) => {
        const a = anchor(`playlist:${id}`);
        if (!a || (!drag && !(id in links && presetIds.has(links[id])))) return null;
        const s = socketOf(a);
        const lit = drag ? target === id : true;
        return (
          <path
            key={`sock-${id}`}
            d={diamond(s, lit ? 6 : 4.5)}
            fill={lit ? 'var(--brutal-black)' : 'transparent'}
            stroke={drag && target === id ? 'var(--brutal-neon)' : 'var(--brutal-white, #fff)'}
            strokeWidth={1.5}
            opacity={drag && target !== id ? 0.45 : 1}
            style={{ pointerEvents: 'none' }}
          />
        );
      })}

      {drag && (() => {
        const af = anchor(fxIconId(drag.presetId));
        if (!af) return null;
        return <path className="fxc-cable fxc-rubber" d={cable(fxJack(af), drag.cursor)} strokeLinecap="round" />;
      })()}

      {/* One jack per FX icon: a small square (the play-order jacks are round). */}
      {presets.map((p) => {
        const a = anchor(fxIconId(p.id));
        if (!a) return null;
        const j = fxJack(a);
        return (
          <g
            key={`jack-${p.id}`}
            className="fxc-jack"
            style={{ pointerEvents: 'auto' }}
            onPointerDown={(e) => {
              e.preventDefault();
              e.stopPropagation();
              setDrag({ presetId: p.id, cursor: localPoint(e) });
            }}
          >
            <circle cx={j.x} cy={j.y} r={12} fill="transparent" />
            <rect x={j.x - 5} y={j.y - 5} width={10} height={10} fill="var(--brutal-white, #fff)" stroke="var(--brutal-black)" strokeWidth={1.5} />
            <title>DRAG ONTO A PLAYLIST TO GIVE IT THIS SOUND</title>
          </g>
        );
      })}
    </svg>
  );
};
