import { Injectable } from '../common/decorators';
import { CreateUserDto } from './dto/create-user.dto';

export interface User extends CreateUserDto {
  id: number;
}

@Injectable()
export class UsersRepository {
  private rows: User[] = [];

  save(dto: CreateUserDto): User {
    const user = { id: this.rows.length + 1, ...dto };
    this.rows.push(user);
    return user;
  }

  findById(id: number): User | undefined {
    return this.rows.find((r) => r.id === id);
  }
}
