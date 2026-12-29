//! tests: J09012 wildcard-at-declared-bound
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=0ad7f9cded8dceae
class Node {}

class NodeList<N extends Node> {}

class Numbers<T extends Number & Comparable<T>> {}

class Casts {
    NodeList<? extends Node> list(Object value) {
        return (NodeList<? extends Node>) value;
    }

    NodeList<? extends Object> wider(Object value) {
        return (NodeList<? extends Object>) value;
    }

    Numbers<? extends Number> numbers(Object value) {
        return (Numbers<? extends Number>) value;
    }
}
