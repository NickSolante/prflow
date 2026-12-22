export function total(items: number[]) {
    return items.reduce(
        (a, b) => a + b, 0);
}

export function label(name: string) {
  return "cart  " + name;
}

export function count(items: number[]) {
    return items.length ;
}

export function banner() {
  return `
    open
  `;
}
