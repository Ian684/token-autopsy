def total(lines, coupon=None):
    subtotal = sum(qty * price for qty, price in lines)
    if coupon == "TEN":
        subtotal = subtotal * 0.9
    elif coupon == "HALF" and subtotal >= 100:
        subtotal = subtotal * 0.5
    return round(subtotal, 2)
