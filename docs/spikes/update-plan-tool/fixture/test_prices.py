from prices import total, show

def test_total():
    assert total([1, 2]) == 3

def test_show():
    assert show([1, 2]) == "3.00 EUR"
