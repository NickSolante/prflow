export const Injectable = () => (target: unknown) => {};
export const Controller = (path: string) => (target: unknown) => {};
export const Post = (path = '') => (t: unknown, k: string, d: PropertyDescriptor) => {};
export const Get = (path = '') => (t: unknown, k: string, d: PropertyDescriptor) => {};
export const OnEvent = (name: string) => (t: unknown, k: string, d: PropertyDescriptor) => {};
export const Entity = (name?: string) => (target: unknown) => {};
