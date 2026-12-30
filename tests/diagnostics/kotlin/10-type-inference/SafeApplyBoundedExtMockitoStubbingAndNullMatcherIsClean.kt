//! expect: none
//! verdict: kotlinc 2.4.20 accept h=05e15c75b983e5b7
open class Base
fun <T : Base> T.handle(args: Array<String>) { args.size }
fun <T : Base> T?.use() {
    this?.apply { handle(arrayOf()) }
}

class Stubbing<T>(val mock: T) {
    fun <R> on(methodCall: T.() -> R): Ongoing<R> = Ongoing()
}
class Ongoing<R>
infix fun <R> Ongoing<R>.doReturn(value: R) {}
inline fun <reified T : Any> mock(stubbing: Stubbing<T>.(T) -> Unit): T = TODO()
interface Resolver {
    fun get(name: String): String
}
val mockedResolver = mock<Resolver> { on { get("a") } doReturn "b" }

interface Matcher<in T> {
    operator fun invoke(actual: T): Boolean
}
val isNullOrEmptyString: Matcher<CharSequence?> = object : Matcher<CharSequence?> {
    override fun invoke(actual: CharSequence?): Boolean = actual.isNullOrEmpty()
}
fun <T> assertThat(actual: T, criteria: Matcher<T>) {}
fun checkNullMatcher() {
    assertThat(null, isNullOrEmptyString)
}
