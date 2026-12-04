import { describe, expect, it } from "vitest";

import { cleanDictation, type DictationVocabulary } from "../dictation";

const vocabulary: DictationVocabulary = {
  agents: ["Builder", "CodeReviewer"],
  terms: ["auth.service.ts", "src/login.tsx", "Fix the login bug", "/review"],
};

const clean = (raw: string) => cleanDictation(raw, vocabulary);

describe("smart dictation", () => {
  it("drops hesitations, noise markers and involuntary repeats", () => {
    expect(clean("ahn eu eu acho que mmm o teste quebrou [BLANK_AUDIO] (risos)")).toBe("Eu acho que o teste quebrou.");
    expect(clean("uh so so the the build is uhm broken")).toBe("So the build is broken.");
    expect(clean("eu vou eu vou rodar os testes")).toBe("Eu vou rodar os testes.");
  });

  it("keeps `um` in Portuguese, where it is a word", () => {
    expect(clean("crie um teste para o login")).toBe("Crie um teste para o login.");
    expect(clean("um so can you check it")).toBe("So can you check it.");
  });

  it("turns spoken punctuation into punctuation", () => {
    expect(clean("oi vírgula tudo certo ponto de interrogação nova linha rode os testes ponto final")).toBe(
      "Oi, tudo certo?\nRode os testes.",
    );
    expect(clean("first comma second full stop then third question mark")).toBe("First, second. Then third?");
  });

  it("writes agents, files, tasks and skills as Cortex spells them", () => {
    expect(clean("arroba builder revise o auth ponto service ponto ts")).toBe("@Builder revise o auth.service.ts");
    expect(clean("code reviewer please look at fix the login bug")).toBe("CodeReviewer please look at Fix the login bug.");
    expect(clean("rode barra review no src barra login ponto tsx")).toBe("Rode /review no src/login.tsx");
    // A plain word is no skill without "barra".
    expect(clean("please review it now")).toBe("Please review it now.");
  });

  it("joins identifiers said with underscore and leaves short or unknown names alone", () => {
    expect(clean("rename user underscore id to account underline id")).toBe("Rename user_id to account_id");
    expect(cleanDictation("ask dev about it", { agents: ["Dev", "QA"], terms: [] })).toBe("Ask Dev about it.");
    expect(cleanDictation("arroba qa check", { agents: ["QA"], terms: [] })).toBe("Arroba qa check.");
  });

  it("does what the user guide's example says", () => {
    expect(
      clean("arroba Builder ahn rode os os testes de integração vírgula depois me diga o que falhou ponto final"),
    ).toBe("@Builder rode os testes de integração, depois me diga o que falhou.");
  });

  it("returns nothing for what is only noise", () => {
    expect(clean("  ahn  [Music]  mmm ")).toBe("");
  });
});
