//! expect: none
//! verdict: kotlinc 2.4.20 accept h=f233a39be87e9c44
interface Named {
    fun name(): String
}

inline fun <reified T : Any> noOp(): T = TODO()

fun named(): Named = object : Named by noOp() {}

class Config {
    var keyFunction: (String) -> String = { it }
}

fun configure(cfg: Config) {
    cfg.keyFunction = { ctx -> ctx.trim() }
}

class Lookup {
    inline fun <reified T : Any> valueOrNull(key: String): T? = null
}

fun Lookup.readList(): List<*> {
    val valuesAsList: List<*> = valueOrNull("k") ?: return emptyList<Any>()
    return valuesAsList
}

class JB(val tag: String)
class StepCfg(val steps: (JB.() -> Unit)?)

fun runSteps(c: StepCfg, j: JB) {
    c.steps?.also { block -> j.block() }
}

enum class Kind { ONE, TWO }

fun sortedKinds(keys: List<String>, map: Map<String, Set<Kind>>): Set<Kind> =
    keys.flatMap { map[it].orEmpty() }.toSortedSet(compareBy { it.ordinal })
