def apply_discount(subtotal, coupon):
    if coupon == "TEN":
        return subtotal * 0.9
    if coupon == "HALF" and subtotal >= 100:
        return subtotal * 0.5
    return subtotal
