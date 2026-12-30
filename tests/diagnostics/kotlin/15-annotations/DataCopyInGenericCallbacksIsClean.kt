//! tests: K15001 data-copy-in-generic-callbacks
//! verdict: kotlinc 2.4.20 accept h=5623f6bb17e86d9e
//! expect: none
data class Form(val fields: Map<String, String>, val errors: List<String> = emptyList())
class Spec<T> {
    fun <U> map(read: (T) -> U, write: (U) -> T): Spec<U> = Spec()
}
fun formSpec(validate: (Form) -> List<String>): Spec<Form> =
    Spec<String>().map({ Form(mapOf("key" to it)) }, { it.fields["key"].orEmpty() })
        .map({ it.copy(errors = validate(it)) }, { it.copy(errors = validate(it)) })
fun update(form: Form): Form = form.copy(errors = listOf("error"))
fun <T> updateAll(items: List<T>, change: (T) -> T): List<T> = items.map(change)
fun changes(items: List<Form>) = updateAll(items) { it.copy(errors = emptyList()) }
