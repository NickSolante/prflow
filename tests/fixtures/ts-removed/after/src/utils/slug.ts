export function slugify(input: string): string {
  const lower = input.toLowerCase();
  return lower.replace(/\s+/g, '-');
}

