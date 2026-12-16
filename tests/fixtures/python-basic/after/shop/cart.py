LIMIT = 20


class Cart:
    def __init__(self):
        self.items = []

    def total(self):
        return self.rounded(sum(self.items))

    def rounded(self, value):
        return round(value, 2)


def price(cart, tax=0):
    if tax:
        return cart.total() + tax
    return cart.total()
