import { Controller, Get } from './common/decorators';

@Controller('health')
export class HealthController {
  @Get()
  check() {
    return { ok: true, at: Date.now() };
  }
}
