import { Injectable } from '../common/decorators';

export function renderSubject(subject: string, invited: boolean): string {
  return invited ? `${subject} (invited)` : subject;
}

@Injectable()
export class MailService {
  send(to: string, subject: string, invited = false): void {
    console.log(`mail to ${to}: ${renderSubject(subject, invited)}`);
  }
}
