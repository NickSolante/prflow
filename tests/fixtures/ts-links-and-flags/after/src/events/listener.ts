import { OnEvent } from '../common/decorators';

export class WelcomeListener {
  @OnEvent('user.created')
  onUserCreated(id: number): void {
    console.log('welcome', id, new Date());
  }
}
