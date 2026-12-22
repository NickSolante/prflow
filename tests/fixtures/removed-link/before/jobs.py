def notify(user):
    print(user)


def close(account):
    account.open = False
    notify(account.user)
