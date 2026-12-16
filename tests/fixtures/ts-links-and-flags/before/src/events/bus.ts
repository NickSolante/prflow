declare const events: { emit(name: string, payload: unknown): void };

export function announce(id: number): void {
  events.emit('user.created', id);
}
