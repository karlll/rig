from config import currency

def total(prices):
    return sum(prices)

def show(prices, unit=None):
    return f"{total(prices):.2f} {currency(unit)}"
