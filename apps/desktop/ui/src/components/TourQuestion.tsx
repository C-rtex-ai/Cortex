import type { OnboardingQuestion } from "../api/types";
import { QUESTIONS, savedValues } from "../onboarding/model";
import { toggledValues } from "../onboarding/tour";
import { useOnboarding } from "../state/OnboardingProvider";
import styles from "./TourQuestion.module.css";

/**
 * One question of the interview as a row of toggles, saved to the Core as soon as an option is pressed. `onSaved`
 * says whether the Core kept it, so the tour around it can show why it did not.
 */
export function TourQuestion({
  question,
  className,
  onSaved,
}: {
  question: OnboardingQuestion;
  className?: string;
  onSaved: (kept: boolean) => void;
}) {
  const { onboarding, update, pending } = useOnboarding();
  const spec = QUESTIONS.find((candidate) => candidate.id === question)!;
  const saved = savedValues(onboarding, question);

  const pick = (option: string | null) => {
    const values = toggledValues(saved, option, spec.multiple);
    if (values === null) return;
    void update({ kind: "answer", question, values }).then(onSaved);
  };

  return (
    <fieldset className={`${styles.question} ${className ?? ""}`} disabled={pending || onboarding === null}>
      <legend className={styles.legend}>{spec.title}</legend>
      <div className={styles.options}>
        {spec.options.map((option) => (
          <button
            key={option.id}
            type="button"
            className={styles.option}
            aria-pressed={saved?.includes(option.id) ?? false}
            title={option.hint}
            onClick={() => pick(option.id)}
          >
            {option.label}
          </button>
        ))}
        {spec.none ? (
          <button type="button" className={styles.option} aria-pressed={saved?.length === 0} onClick={() => pick(null)}>
            {spec.none}
          </button>
        ) : null}
      </div>
    </fieldset>
  );
}
