//! tests: J04007 type-parameter-named-like-an-auxiliary-class
//! expect: none
//! xlint: auxiliaryclass
//! verdict: javac 27.0.1.1 accept h=60bce123278c56e9
// ===== file: p/Y.java =====
package p;
public class Y {}
class Input {}
class Item {}
// ===== file: p/U.java =====
package p;
interface Source<Input> {
    Input next();
}
class U {
    <Item> Item first(java.util.List<Item> items) {
        return items.get(0);
    }
}
record Pair<Input>(Input left, Input right) {
    Input pick() {
        return left;
    }
}
