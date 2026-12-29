//! expect: none
// `mapNotNull` with a lambda is an argument of the overloaded `addAll`: its
// element type comes from the lambda's result.
class Component(val children: List<Component>?)

class Menu

fun toMenu(component: Component): Menu? = null

fun menus(component: Component): List<Menu> {
    val list = mutableListOf<Menu>()
    list.addAll(component.children.orEmpty().mapNotNull { toMenu(it) })
    return list
}
