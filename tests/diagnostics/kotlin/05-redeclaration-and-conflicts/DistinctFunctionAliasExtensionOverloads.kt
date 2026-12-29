//! expect: none
//! tests: K05003 distinct-overloads
//! verdict: kotlinc 2.4.20 accept h=68f5d75da8caebbc
class Ws
class Sse
class Request
class WsResponse
class SseResponse
class Config
class Server

typealias WsConsumer = (Ws) -> Unit
typealias SseConsumer = (Sse) -> Unit
typealias WsHandler = (Request) -> WsResponse
typealias SseHandler = (Request) -> SseResponse

@JvmName("wsConsumerAsServer")
fun WsConsumer.asServer(config: Config): Server = Server()
@JvmName("sseConsumerAsServer")
fun SseConsumer.asServer(config: Config): Server = Server()
@JvmName("sseHandlerAsServer")
fun SseHandler.asServer(config: Config): Server = Server()
@JvmName("wsHandlerAsServer")
fun WsHandler.asServer(config: Config): Server = Server()
