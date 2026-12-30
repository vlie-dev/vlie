//! verdict: kotlinc 2.4.20 accept h=b6a537ba5655afad
//! tests: K05003 function-receiver-signature-overloads
//! tests: K06008 function-receiver-signature-overloads
//! expect: none
class Request
class ResponseA(val consume: ConsumerA)
class ResponseB(val consume: ConsumerB)
class ChannelA
class ChannelB
typealias ConsumerA = (ChannelA) -> Unit
typealias ConsumerB = (ChannelB) -> Unit
typealias HandlerA = (Request) -> ResponseA
typealias HandlerB = (Request) -> ResponseB
class Server
class Config
@JvmName("consumerAStart")
fun ConsumerA.start(config: Config): Server = { _: Request -> ResponseA(this) }.start(config)
@JvmName("consumerBStart")
fun ConsumerB.start(config: Config): Server = { _: Request -> ResponseB(this) }.start(config)
@JvmName("handlerAStart")
fun HandlerA.start(config: Config): Server = Server()
@JvmName("handlerBStart")
fun HandlerB.start(config: Config): Server = Server()

fun typed(handler: HandlerA): Server = handler.start(Config())
@JvmName("directA")
fun ((Request) -> ResponseA).dispatch(): Int = 0
@JvmName("directB")
fun ((Request) -> ResponseB).dispatch(): String = ""
fun direct(): Int = { _: Request -> ResponseA {} }.dispatch()

fun local(handler: HandlerB): String {
    fun HandlerA.pick(): Int = 0
    fun HandlerB.pick(): String = ""
    return handler.pick()
}
fun property(handler: HandlerB): String {
    val pick: HandlerA.() -> Int = { 0 }
    fun HandlerB.pick(): String = ""
    return handler.pick()
}

fun <T : HandlerA> bounded(handler: T): Server = handler.start(Config())
fun <R> ((Request) -> R).produce(): R = this(Request())
fun generic(handler: HandlerA): ResponseA = handler.produce()
