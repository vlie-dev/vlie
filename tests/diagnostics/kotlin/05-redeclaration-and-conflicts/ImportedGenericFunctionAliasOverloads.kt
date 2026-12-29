//! expect: none
//! tests: K05003 distinct-overloads
//! verdict: kotlinc 2.4.20 accept h=dc51cc6e32b543e8
// ===== file: Aliases.kt =====
package api

class Ws
class Sse
class Request
class WsResponse
class SseResponse

typealias Consumer<T> = (T) -> Unit
typealias Handler<T> = (Request) -> T
// ===== file: Use.kt =====
package server

import api.Consumer
import api.Handler
import api.Ws
import api.Sse
import api.WsResponse
import api.SseResponse

@JvmName("wsConsumer")
fun Consumer<Ws>.serve() {}
@JvmName("sseConsumer")
fun Consumer<Sse>.serve() {}
@JvmName("wsHandler")
fun Handler<WsResponse>.serve() {}
@JvmName("sseHandler")
fun Handler<SseResponse>.serve() {}
