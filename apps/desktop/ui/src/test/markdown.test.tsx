import { act, render, screen, within } from "@testing-library/react";
import { describe, expect, it } from "vitest";

import { Markdown } from "../components/Markdown";
import { FakeCore, makeAgent } from "./fakeCore";
import { openPage, renderApp } from "./renderApp";

const draw = (text: string) => render(<Markdown text={text} />).container;

describe("Markdown", () => {
  it("draws what agents write: headings, emphasis, lists, code and tables", () => {
    const page = draw(
      "## Result\n**done** and `a<b`\n\n- [x] one\n- two\n\n3. three\n\n```ts\nlet a = 1;\n```\n\n| k | v |\n|---|--:|\n| a | 1 |",
    );

    expect(page.querySelector("h4")?.textContent).toBe("Result");
    expect(page.querySelector("strong")?.textContent).toBe("done");
    expect(page.querySelector("code")?.textContent).toBe("a<b");
    expect(page.querySelectorAll("li")).toHaveLength(3);
    expect(screen.getByRole("checkbox", { name: "Done" })).toBeDisabled();
    expect(page.querySelector("ol")?.getAttribute("start")).toBe("3");
    expect(page.querySelector("pre")?.textContent).toBe("let a = 1;");
    expect(page.querySelectorAll("td")).toHaveLength(2);
  });

  it("keeps line breaks, and the code of a fence still being written", () => {
    const page = draw("first\nsecond\n\n```\n**not bold**");

    expect(page.querySelectorAll("br")).toHaveLength(1);
    expect(page.querySelector("pre")?.textContent).toBe("**not bold**");
    expect(page.querySelector("strong")).toBeNull();
  });

  it("never turns agent text into live HTML, a followed link or a loaded image", () => {
    const page = draw(
      '<img src=x onerror="alert(1)"> <script>x()</script>\n\n<div onclick="y()">block</div>\n\n[click](javascript:alert(1)) ![pic](https://example.com/p.png?k=secret)',
    );

    expect(page.querySelectorAll("img, script, a, iframe, [onclick], [onerror]")).toHaveLength(0);
    expect(page.textContent).toContain('<img src=x onerror="alert(1)">');
    expect(page.textContent).toContain('<div onclick="y()">block</div>');
    expect(page.textContent).toContain("click (javascript:alert(1))");
    expect(page.textContent).toContain("[image: pic] (https://example.com/p.png?k=secret)");
  });

  it("shows a bare address once, and loses no line that looks like a link definition", () => {
    const page = draw("see https://example.com/a\n\n[error]: failed");

    expect(page.textContent).toContain("see https://example.com/a");
    expect(page.textContent).not.toContain("(https://example.com/a)");
    expect(page.textContent).toContain("[error]: failed");
  });

  it("formats an agent's group post with its mentions marked, and leaves the person's own as typed", async () => {
    const alpha = makeAgent({ display_name: "alpha", state: "READY" });
    const core = new FakeCore({ agents: [alpha] });
    core.addGroupPost({ author_kind: "user", author_agent_id: null, author_name: "User", text: "keep **these** stars" });
    const { user } = await renderApp(core);
    await openPage(user, "Chats");
    await act(async () => {
      core.addGroupPost({
        author_kind: "agent",
        author_agent_id: alpha.agent_id,
        author_name: "alpha",
        text: "**Found it**, @alpha: see `@alpha`",
        mentions: [alpha.agent_id],
      });
    });

    const list = within(screen.getByRole("list", { name: "Messages" }));
    const theirs = await list.findByRole("listitem", { name: "alpha" });
    expect(within(theirs).getByText("Found it").tagName).toBe("STRONG");
    expect(theirs.querySelectorAll("strong")).toHaveLength(2);
    expect(theirs.querySelector("code")?.textContent).toBe("@alpha");
    expect(list.getByText("keep **these** stars")).toBeInTheDocument();
  });
});
