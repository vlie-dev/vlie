class Counter

operator fun Counter.dec(amount: Int, step: Int): Counter = this

operator fun Counter.unaryMinus(amount: Int): Counter = this
                            // ^^^^^^^^^^^^^ K18002
