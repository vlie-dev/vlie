//! tests: K13005 inherited-delegated-map-and-generic-forwarding
//! verdict: kotlinc 2.4.20 accept h=7f7366dfc0b3f4e6
//! expect: none
abstract class SortedData(private val contents: MutableMap<String, Any?>) :
    MutableMap<String, Any?> by contents {
    override val entries get() = contents.toSortedMap().entries
}
class Node : SortedData(mutableMapOf())
interface Request { fun path(): String }
interface Routed { fun route(): String }
class Combined : Request, Routed {
    override fun path() = "path"
    override fun route() = "route"
}
fun <T> forward(value: T): T = value
abstract class RequestBase(request: Combined) : Request by forward<Request>(request), Routed by request
class Child : RequestBase(Combined())
abstract class ResponseBase(request: Request) : Request by forward(request)
data class Reply(val input: Request) : ResponseBase(input)
