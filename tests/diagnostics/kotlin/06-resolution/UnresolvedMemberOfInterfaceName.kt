interface Codec

fun encode(): Int = Codec.MAGIC
                 // ^^^^^^^^^^^ K06004
