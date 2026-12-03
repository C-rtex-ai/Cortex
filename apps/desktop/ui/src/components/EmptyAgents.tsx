import { Plus } from "lucide-react";

import { Button } from "./Button";
import styles from "./EmptyAgents.module.css";

// The Cortex mark drawn in characters (generated once from assets/logo.png).
const LOGO = `
                             ..
                         :*%@@@@%*-
                        *@@@@@@@@@@#
                       +@@@@@@@@@@@@*
                       *@@@@@@@@@@@@#
                       .%@@@@@@@@@@%:
                         +%@@@@@@@+
                           #@@@@#.
                           .@@@@:
                           -@@@@=
      :=+++=:             =@@@@@@=             .=+++=:
    :%@@@@@@@%-         -%@@@%%@@@%=         :%@@@@@@@%-
   .@@@@@@@@@@@#=::::=*@@%=.    .-#@@#=-:::=#@@@@@@@@@@@:
   -@@@@@@@@@@@@@@@@@@@@+          =@@@@@@@@@@@@@@@@@@@@+
    %@@@@@@@@@@#**#@@@@%            #@@@@#**#@@@@@@@@@@%.
     +%@@@@@#=      =%@%            #@@=      -#@@@@@%+.
       .:::          .@@+          =@@:          :::.
                      +@@%=.    .-#@@*
                      *@@@@@@%%%@@@@@#
                     =@@@%+-::.:-+%@@@+
                .::=#@@%-          :%@@%+-:.
             :*@@@@@@@@:            .@@@@@@@@#-
            +@@@@@@@@@@:             @@@@@@@@@@*
            @@@@@@@@@@@=            -@@@@@@@@@@@.
            #@@@@@@@@@@:            .@@@@@@@@@@%
             *@@@@@@@#:              .#@@@@@@@*.
              .-=++-.                  .-=+=-.
`;

/** What the Agents page shows before the first agent: the mark, one sentence and the one action. */
export function EmptyAgents({ onAdd }: { onAdd: () => void }) {
  return (
    <section className={styles.empty} aria-label="No agents yet">
      <pre className={styles.logo} role="img" aria-label="Cortex">
        {LOGO.slice(1, -1)}
      </pre>
      <p className={styles.text}>No agents created yet, create one clicking &ldquo;New agent&rdquo; button</p>
      <Button variant="primary" onClick={onAdd}>
        <Plus size={15} strokeWidth={2} aria-hidden="true" />
        New agent
      </Button>
    </section>
  );
}
