//! verdict: kotlinc 2.4.20 reject h=ec85313f72424979 ARGUMENT_TYPE_MISMATCH@22:10
//! tests: K11003 nullable-lambda-result
// A nullable lambda result bounds `R` of `(T) -> R?` by its non-null part,
// and `R` of `(T) -> R` by itself.
class Menu

fun find(name: String): Menu? = null

fun take(menus: Collection<Menu>) {}

fun <T, R : Any> T.pick(transform: (T) -> R?): R = transform(this)!!

fun takeMenu(menu: Menu) {}

fun nonNull(names: List<String>) {
    take(names.mapNotNull { find(it) })
    take(names.mapNotNull { null as Menu? })
    takeMenu("".pick { find(it) })
}

fun nullable(names: List<String>) {
    take(names.map { find(it) })
 // ^^^^^^^^^^^^^^^^^^^^^^^^^^^^ K11003
}
