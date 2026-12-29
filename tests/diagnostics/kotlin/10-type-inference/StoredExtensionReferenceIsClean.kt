//! tests: K06004 stored-extension-reference
//! varies: the reference is stored, passed through a type parameter, or held by a lambda's `it` or by `this`.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=065ccef6d8bae4cc
fun Int.ext(text: String): String = text + this

fun Int.twice(): Int = this * 2

val String.width: Int get() = length

fun apply(block: Int.(String) -> String): String = 1.block("")

fun applyPlain(block: (Int, String) -> String): String = block(1, "")

fun <T> keep(value: T): T = value

class Holder {
    val stored = Int::ext

    fun inferred() = Int::ext

    fun useAll(): String = stored.name + 2.stored("b") + inferred().name + stored(1, "")
}

fun uses(values: List<Int>, flag: Boolean): String {
    val reference = Int::ext
    val name: String = reference.name
    val onReceiver: String = 2.reference("a")
    val plain: String = reference(2, "a")
    val invoked: String = reference.invoke(2, "a")
    val called: String = reference.call(2, "a")
    val typed: Int.(String) -> String = reference
    val plainTyped: (Int, String) -> String = reference
    val twice = Int::twice
    val mapped: List<Int> = values.map(twice)
    val doubled: Int = 4.let(twice)
    val doubledOn: Int = 4.twice()
    val kept = keep(Int::ext)
    val inWith: String = with(Int::ext) { name + invoke(1, "c") }
    val viaRun = run { Int::ext }
    val either = if (flag) reference else kept
    val list = listOf(Int::ext, reference)
    val first: String = list.first().name + 1.(list.first())("x")
    val property = String::width
    val got: Int = property.get("a") + property("b")
    val any: Any = reference
    val back = reference.let { it.name + it(3, "z") + 3.it("z") }
    return name + onReceiver + plain + invoked + called + 1.typed("") + plainTyped(1, "") + mapped + doubled +
        doubledOn + kept.name + 1.kept("") + inWith + viaRun.name + viaRun(1, "") + either.name +
        apply(reference) + applyPlain(reference) + apply(kept) + first + got + any + back
}

fun onThis() = with(Int::ext) { 2.this("") }

fun nameOfThis() = with(Int::ext) { 2.this("") + name }

fun onImplicit(holder: Holder): String = with(holder) { 2.stored("b") + stored.name }

fun heldByIt(blocks: List<Int.(String) -> String>): List<String> = blocks.map { 3.it("z") }

fun (Int.(String) -> String).calledOnThis(): String = 3.this("z")

fun heldByThis(blocks: List<Int.(String) -> String>): List<String> = blocks.map { with(it) { 4.this("z") } }
