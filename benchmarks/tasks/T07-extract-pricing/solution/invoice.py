from pricing import apply_discount


def invoice_total(lines, coupon=None, shipping=0):
    subtotal = sum(qty * price for qty, price in lines)
    return round(apply_discount(subtotal, coupon) + shipping, 2)
