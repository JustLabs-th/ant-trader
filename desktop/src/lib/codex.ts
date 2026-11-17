// The chat components came from the Ant Code app, where this module is its
// engine client. Ant Trader keeps only the types those components use.

export type Decision = 'approve' | 'always' | 'deny';

/** Something `/name` runs. Ant Trader offers none. */
export interface SlashCommand {
  name: string;
  description: string;
  kind: 'app' | 'command' | 'skill';
  args?: string;
}

export interface TokenBreakdown {
  total: number;
  input: number;
  cached: number;
  output: number;
  reasoning: number;
}
