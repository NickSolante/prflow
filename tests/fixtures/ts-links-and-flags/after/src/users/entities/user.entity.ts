import { Entity } from '../../common/decorators';

@Entity('users')
export class UserEntity {
  id!: number;
  email!: string;
  invitedBy?: number;
}
