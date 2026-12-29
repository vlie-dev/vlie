//! from: lucene/TestIOContext.java
//! tests: J06006 array-switch-length
//! tests: J08004 array-switch-index
//! expect: none
//! verdict: javac 27.0.1.1 accept h=65d7416c6ac3bb03
class ArraySwitchJoin {
    enum First { A }
    enum Second { B }

    Object item(int index) {
        var entries = switch (index) {
            case 1 -> First.values();
            default -> Second.values();
        };
        return entries[index % entries.length];
    }
}
