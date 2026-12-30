//! expect: none
class Receiver(val util: Int)
fun java(): Receiver = Receiver(1)
fun direct(): Int = java().util
fun parenthesized(): Int = (java()).util
