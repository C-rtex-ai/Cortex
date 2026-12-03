import { motion } from "motion/react";
import { useState, type ReactNode } from "react";

import styles from "./Charts.module.css";

export interface Slice {
  label: string;
  value: number;
  color: string;
  /** How the value reads on hover; the raw number when absent. */
  display?: string;
}

const EASE = [0.23, 1, 0.32, 1] as const;

/**
 * A ring of slices. The centre says the whole until the pointer rests on a slice; then it says that slice. Each
 * slice also carries its number in a title, so nothing is told by colour alone.
 */
export function Donut({
  slices,
  center,
  caption,
  label,
  size = 148,
  thickness = 16,
}: {
  slices: Slice[];
  center: ReactNode;
  caption: string;
  label: string;
  size?: number;
  thickness?: number;
}) {
  const [hover, setHover] = useState<number | null>(null);
  const radius = (size - thickness) / 2;
  const circumference = 2 * Math.PI * radius;
  const total = slices.reduce((sum, slice) => sum + Math.max(0, slice.value), 0);
  const gap = slices.filter((slice) => slice.value > 0).length > 1 ? 3 : 0;
  let offset = 0;
  const focused = hover === null ? null : slices[hover];

  return (
    <figure className={styles.donut} style={{ width: size, height: size }} aria-label={label}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} aria-hidden="true">
        <circle className={styles.ring} cx={size / 2} cy={size / 2} r={radius} strokeWidth={thickness} />
        {total > 0
          ? slices.map((slice, index) => {
              const length = (Math.max(0, slice.value) / total) * circumference;
              const drawn = Math.max(0, length - gap);
              const start = offset;
              offset += length;
              return (
                <motion.circle
                  key={slice.label}
                  className={`${styles.slice} ${hover !== null && hover !== index ? styles.dim : ""}`}
                  cx={size / 2}
                  cy={size / 2}
                  r={radius}
                  stroke={slice.color}
                  strokeWidth={hover === index ? thickness + 4 : thickness}
                  strokeDashoffset={-start}
                  transform={`rotate(-90 ${size / 2} ${size / 2})`}
                  initial={{ strokeDasharray: `0 ${circumference}` }}
                  animate={{ strokeDasharray: `${drawn} ${circumference - drawn}` }}
                  transition={{ duration: 0.8, ease: EASE, delay: index * 0.06 }}
                  onMouseEnter={() => setHover(index)}
                  onMouseLeave={() => setHover(null)}
                >
                  <title>{`${slice.label}: ${slice.display ?? slice.value}`}</title>
                </motion.circle>
              );
            })
          : null}
      </svg>
      <figcaption className={styles.center}>
        <strong className={styles.centerValue}>{focused ? (focused.display ?? focused.value) : center}</strong>
        <span className={styles.centerCaption}>{focused ? focused.label : caption}</span>
      </figcaption>
    </figure>
  );
}

export interface Bar {
  name: string;
  value: number;
  color: string;
  display: string;
}

export interface Column {
  label: string;
  icon?: ReactNode;
  bars: Bar[];
}

/** Columns side by side; the pointer on a bar shows its number above it. `max` fixes the scale (100 for percents). */
export function Columns({ columns, max, height = 168, label }: { columns: Column[]; max?: number; height?: number; label: string }) {
  const [hover, setHover] = useState<string | null>(null);
  const top = max ?? Math.max(1, ...columns.flatMap((column) => column.bars.map((bar) => bar.value)));
  return (
    <div className={styles.columns} role="group" aria-label={label}>
      <div className={styles.plot} style={{ height }}>
        {[0.5, 1].map((line) => (
          <span key={line} className={styles.gridline} style={{ bottom: `${line * 100}%` }} aria-hidden="true" />
        ))}
        {columns.map((column) => (
          <div className={styles.group} key={column.label}>
            {column.bars.map((bar) => {
              const id = `${column.label}/${bar.name}`;
              return (
                <div
                  key={bar.name}
                  className={styles.barSlot}
                  onMouseEnter={() => setHover(id)}
                  onMouseLeave={() => setHover(null)}
                  title={`${column.label} · ${bar.name}: ${bar.display}`}
                >
                  {hover === id ? <span className={styles.tip}>{bar.display}</span> : null}
                  <motion.span
                    className={`${styles.bar} ${hover !== null && hover !== id ? styles.dim : ""}`}
                    style={{ height: `${Math.max(1.5, (bar.value / top) * 100)}%`, background: bar.color, originY: 1 }}
                    initial={{ scaleY: 0 }}
                    animate={{ scaleY: 1 }}
                    transition={{ duration: 0.6, ease: EASE }}
                  />
                </div>
              );
            })}
          </div>
        ))}
      </div>
      <div className={styles.labels}>
        {columns.map((column) => (
          <span className={styles.columnLabel} key={column.label}>
            {column.icon}
            <span>{column.label}</span>
          </span>
        ))}
      </div>
    </div>
  );
}

/** What is left of a window as a bar that empties: calm while there is room, warm when it runs low. */
export function Meter({ remaining, label }: { remaining: number; label: string }) {
  const tone = remaining <= 10 ? styles.low : remaining <= 30 ? styles.mid : "";
  return (
    <span
      className={styles.meter}
      role="meter"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(remaining)}
    >
      <motion.span
        className={`${styles.meterFill} ${tone}`}
        initial={{ width: 0 }}
        animate={{ width: `${remaining}%` }}
        transition={{ duration: 0.7, ease: EASE }}
      />
    </span>
  );
}

/** A number that matters, big, with what it counts under it. */
export function Stat({ value, label, icon, hint }: { value: string; label: string; icon?: ReactNode; hint?: string }) {
  return (
    <div className={styles.stat} title={hint}>
      <span className={styles.statLabel}>
        {icon}
        {label}
      </span>
      <strong className={styles.statValue}>{value}</strong>
    </div>
  );
}

export function Legend({ items, row = false }: { items: { label: string; color: string; value?: string }[]; row?: boolean }) {
  return (
    <ul className={`${styles.legend} ${row ? styles.legendRow : ""}`}>
      {items.map((item) => (
        <li key={item.label}>
          <span className={styles.swatch} style={{ background: item.color }} aria-hidden="true" />
          <span>{item.label}</span>
          {item.value ? <strong>{item.value}</strong> : null}
        </li>
      ))}
    </ul>
  );
}
