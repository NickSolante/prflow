import { slugify } from './slug';
declare const it: any, expect: any;
it('slugifies', () => { expect(slugify('A B')).toBe('a-b'); });
