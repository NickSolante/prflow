import { Controller, Get } from './common/decorators';
import { slugify, titleCase } from './utils/slug';

@Controller('health')
export class HealthController {
  @Get()
  check() {
    return { ok: true, name: titleCase(slugify('health')) };
  }
}
