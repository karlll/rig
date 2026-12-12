import math

def area(kind, size):
    if kind == "circle":
        return math.pi * size ** 2
    if kind == "square":
        return size ** 2
    raise ValueError(kind)
