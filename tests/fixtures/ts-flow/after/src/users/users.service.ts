import { Injectable } from '../common/decorators';
import { CreateUserDto } from './dto/create-user.dto';
import { assertInvite } from './invites';
import { Notifier } from './notifier';
import { User, UsersRepository } from './users.repository';

@Injectable()
export class UsersService {
  constructor(
    private readonly repo: UsersRepository,
    private readonly notifier: Notifier,
  ) {}

  create(dto: CreateUserDto): User {
    assertInvite(dto);
    const user = this.repo.save(dto);
    if (dto.inviteCode) {
      this.notifier.userCreated(user);
    } else {
      this.logSkipped(user);
    }
    return user;
  }

  createMany(dtos: CreateUserDto[]): User[] {
    const out: User[] = [];
    for (const dto of dtos) {
      out.push(this.create(dto));
    }
    return out;
  }

  private logSkipped(user: User): void {
    console.log(`no invite for ${user.email}`);
  }

  findOne(id: number): User | undefined {
    return this.repo.findById(id);
  }
}
