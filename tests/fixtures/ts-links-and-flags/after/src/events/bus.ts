declare const events: { emit(name: string, payload: unknown): void };

export function announce(id: number): void {
  if (id > 0) {
    events.emit('user.created', id);
  }
}
