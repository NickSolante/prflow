import { Controller, Get, Post } from '../common/decorators';
import { CreateUserDto } from './dto/create-user.dto';
import { UsersService } from './users.service';

@Controller('users')
export class UsersController {
  constructor(private readonly users: UsersService) {}

  @Post()
  create(body: CreateUserDto) {
    return this.users.create(body);
  }

  @Post('bulk')
  createBulk(body: CreateUserDto[]) {
    return this.users.createMany(body);
  }

  @Get(':id')
  findOne(id: string) {
    return this.users.findOne(Number(id));
  }
}
