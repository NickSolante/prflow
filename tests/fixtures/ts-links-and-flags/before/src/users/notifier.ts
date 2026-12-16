import { MailService } from '../mail/mail.service';
import { User } from './users.repository';

export class Notifier {
  constructor(private readonly mail: MailService) {}

  userCreated(user: User): void {
    this.mail.send(user.email, 'Welcome');
  }
}
