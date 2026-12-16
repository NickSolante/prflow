import { Injectable } from '../common/decorators';

@Injectable()
export class MailService {
  send(to: string, subject: string, urgent: boolean): void {
    console.log(`mail to ${to}: ${subject}`, urgent);
  }
}
