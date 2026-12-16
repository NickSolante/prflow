export function slugify(input: string): string {
  return input.trim().toLowerCase().replace(/\s+/g, '-');
}

export function titleCase(input: string): string {
  return input.replace(/\b\w/g, (c) => c.toUpperCase());
}

export function unusedHelper(): number {
  return 1;
}
