//! verdict: kotlinc 2.4.20 accept h=9277c42f9f09dfe5
//! tests: K02010 compatible-modifiers
//! expect: none
public open class Base
abstract class Sub : Base() {
    abstract override fun toString(): String
}
