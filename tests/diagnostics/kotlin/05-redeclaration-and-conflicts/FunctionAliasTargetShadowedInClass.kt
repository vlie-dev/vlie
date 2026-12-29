//! expect: none
//! tests: K05003 distinct-overloads
//! verdict: kotlinc 2.4.20 accept h=946649e68954284f
class Ws
class Sse

typealias WsConsumer = (Ws) -> Unit
typealias Consumer<T> = (T) -> Unit

class Box {
    class Ws

    @JvmName("outerConsumer")
    fun WsConsumer.asServer() {}
    @JvmName("innerConsumer")
    fun ((Ws) -> Unit).asServer() {}

    @JvmName("outerArgument")
    fun WsConsumer.consume() {}
    @JvmName("innerArgument")
    fun Consumer<Ws>.consume() {}
}

class AliasBox {
    typealias Ws = Sse

    @JvmName("originalConsumer")
    fun WsConsumer.asServer() {}
    @JvmName("shadowedConsumer")
    fun ((Ws) -> Unit).asServer() {}
}
