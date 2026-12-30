//! tests: K12004 nullable-keys-and-completed-function-results
//! verdict: kotlinc 2.4.20 accept h=33e7bb44d8bf835b
//! expect: none
class Key(val value: String)
fun interface Matcher<in T> { fun matches(value: T): Boolean }
fun <T> present(): Matcher<T?> = Matcher { it != null }
fun <T> equal(value: T): Matcher<T> = Matcher { it == value }
fun <T> check(value: T, matcher: Matcher<T>) {}
fun compare(first: Map<String, Key>, second: Map<String, Key>, key: Key?) {
    check(first[key.toString()], present())
    check(first[key.toString()], equal(second[key.toString()]))
}
class Message(val text: String) { fun toMessage() = text }
fun bytes(messages: List<Message>, out: java.io.OutputStream) {
    out.use { stream -> messages.forEach { stream.write(it.toMessage().toByteArray()) } }
}
fun interface Handler { fun receive(): Message }
fun message(handler: Handler?) = handler?.receive() ?: error("missing")
fun content(handler: Handler?): String = message(handler).text
