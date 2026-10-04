import styles from "./SearchBar.module.css";

export function SearchBar({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  return (
    <div className={styles.bar}>
      <input
        className={styles.input}
        type="text"
        aria-label="Search agents"
        placeholder="Search agents by name, ID or runtime"
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
    </div>
  );
}
