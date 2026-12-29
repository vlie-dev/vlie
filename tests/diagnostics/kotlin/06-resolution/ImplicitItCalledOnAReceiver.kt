//! verdict: kotlinc 2.4.20 accept h=6f1975330bbea4cf
//! expect: none
class Sink {
    fun write(text: String) {}
}

class Box


fun implicit(all: List<Sink.() -> Unit>, sink: Sink) {
    all.forEach { sink.it() }
}

fun arguments(all: List<Sink.(Int) -> String>, sink: Sink): List<String> = all.map { sink.it(1) }

fun safe(all: List<Sink.() -> Unit>, sink: Sink?) {
    all.forEach { sink?.it() }
}

fun nested(all: List<Sink.() -> Unit>, sink: Sink) {
    all.forEach { run { sink.it() } }
}


interface HasIt {
    fun it(): Int
}

interface Other

fun <T : HasIt> bound(all: List<Any.() -> String>, x: T): List<Int> = all.map { x.it() }

fun <T> intersected(all: List<Any.() -> String>, x: T): List<Int> where T : HasIt, T : Other = all.map { x.it() }

fun nullableFormal(all: List<Sink?.() -> Unit>, sink: Sink?) {
    all.forEach { sink.it() }
    all.forEach { sink?.it() }
}

fun Box.it(s: String): Int = s.length

fun extensionForTheArgument(all: List<Box.(Int) -> String>, box: Box): List<Int> = all.map { box.it("a") }

class Pipe

fun Pipe.it(): Int = 1

fun extensionPastANullableValue(all: List<(Pipe.() -> String)?>, pipe: Pipe): List<Int> = all.map { pipe.it() }

fun callback(all: List<Sink.((Int) -> Unit) -> Unit>, sink: Sink) {
    all.forEach { sink.it { n -> val x: Int = n + 1 } }
}

fun safeCallback(all: List<Sink.((Int) -> Unit) -> Unit>, sink: Sink?) {
    all.forEach { sink?.it { n -> val x: Int = n + 1 } }
}
