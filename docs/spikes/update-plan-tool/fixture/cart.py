from prices import total, show

class Cart:
    def __init__(self):
        self.prices = []

    def add(self, price):
        self.prices.append(price)

    def total(self):
        return total(self.prices)

    def receipt(self):
        return "Total: " + show(self.prices)
