import { Injectable } from '../common/decorators';
import { CreateUserDto } from './dto/create-user.dto';
import { Notifier } from './notifier';
import { User, UsersRepository } from './users.repository';

@Injectable()
export class UsersService {
  constructor(
    private readonly repo: UsersRepository,
    private readonly notifier: Notifier,
  ) {}

  create(dto: CreateUserDto): User {
    const user = this.repo.save(dto);
    this.notifier.userCreated(user);
    return user;
  }

  findOne(id: number): User | undefined {
    return this.repo.findById(id);
  }
}
