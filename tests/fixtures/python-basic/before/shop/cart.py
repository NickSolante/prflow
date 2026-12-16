LIMIT = 10


class Cart:
    def __init__(self):
        self.items = []

    def total(self):
        return sum(self.items)


def price(cart):
    return cart.total()
