//! expect: none
package example

interface Bound

class Argument

open class Base<A>

class Uses<T : Bound> : Base<Argument>() {
    private enum class Bound { ONE }

    private enum class Argument { ONE }
}
