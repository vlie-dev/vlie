//! tests: J06003 member-type-in-own-supertype-clause
//! expect: none
//! verdict: javac 25.0.5 accept h=86803dc6e81a72de
interface Filterable<T> {
    abstract class AbstractBase<T> implements Filterable<T> {}
}

interface Annotations extends Filterable<String> {
    abstract class AbstractBase extends Filterable.AbstractBase<String> implements Annotations {}

    class Loaded extends AbstractBase {}
}
