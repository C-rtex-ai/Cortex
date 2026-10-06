import { NOT_AVAILABLE } from "../notAvailable";
import styles from "./SearchBar.module.css";

interface SearchBarProps {
  value: string;
  onChange: (value: string) => void;
  label: string;
  placeholder: string;
  /**
   * The design's overall progress (label and 3px bar, Agents only). It has no
   * source until tasks exist, so it is drawn inert and empty.
   */
  overallProgress?: boolean;
}

export function SearchBar({ value, onChange, label, placeholder, overallProgress = false }: SearchBarProps) {
  return (
    <div className={styles.bar}>
      <div className={styles.row}>
        <input
          className={styles.input}
          type="text"
          aria-label={label}
          placeholder={placeholder}
          value={value}
          onChange={(event) => onChange(event.target.value)}
        />
        {overallProgress ? (
          <span className={styles.overall} title={NOT_AVAILABLE}>
            —
          </span>
        ) : null}
      </div>
      {overallProgress ? (
        <div className={styles.track} data-testid="overall-progress" aria-hidden="true">
          <div className={styles.fill} />
        </div>
      ) : null}
    </div>
  );
}
