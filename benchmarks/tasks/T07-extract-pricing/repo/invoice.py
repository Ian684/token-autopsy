def invoice_total(lines, coupon=None, shipping=0):
    subtotal = sum(qty * price for qty, price in lines)
    if coupon == "TEN":
        subtotal = subtotal * 0.9
    elif coupon == "HALF":
        subtotal = subtotal * 0.5
    return round(subtotal + shipping, 2)
