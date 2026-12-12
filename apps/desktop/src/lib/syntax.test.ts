import { describe, expect, it } from "vitest";
import fs from "node:fs";
import path from "node:path";
import { parseContent } from "./syntax";

interface SharedCase {
  name: string;
  input: string;
  expected_explicit_tags: string[];
  expected_expanded_tags: string[];
  expected_refs: string[];
}

interface SharedSuite {
  cases: SharedCase[];
}

describe("shared tag & memo reference syntax suite", () => {
  const suitePath = path.resolve(__dirname, "../../../../shared/tag-syntax-tests.json");
  const suite: SharedSuite = JSON.parse(fs.readFileSync(suitePath, "utf-8"));

  it("loads shared test cases", () => {
    expect(suite.cases.length).toBeGreaterThan(10);
  });

  for (const testCase of suite.cases) {
    it(testCase.name, () => {
      const parsed = parseContent(testCase.input);
      expect(parsed.explicitTags).toEqual(testCase.expected_explicit_tags);
      expect(parsed.tags).toEqual(testCase.expected_expanded_tags);
      expect(parsed.referencedIds).toEqual(testCase.expected_refs);
    });
  }
});
