import { Injectable } from '../common/decorators';

@Injectable()
export class MailService {
  send(to: string, subject: string): void {
    console.log(`mail to ${to}: ${subject}`);
  }
}
