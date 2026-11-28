from pricing import apply_discount


def total(lines, coupon=None):
    subtotal = sum(qty * price for qty, price in lines)
    return round(apply_discount(subtotal, coupon), 2)
