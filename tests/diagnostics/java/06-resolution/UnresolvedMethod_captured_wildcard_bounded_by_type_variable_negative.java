//! tests: J06005 method-found-through-a-capture-bounded-by-a-type-variable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f7b807e7aa40af00
import java.util.List;

interface Sym {}
interface Mirror {
    default Sym getSymbol() { return null; }
}

class Ambiguity {
    <T extends Mirror> Sym first(List<? extends T> found) {
        return found.get(0).getSymbol();
    }

    <T extends Mirror & Comparable<T>> int compare(List<? extends T> found) {
        return found.get(0).compareTo(found.get(1)) + (found.get(0).getSymbol() == null ? 0 : 1);
    }
}
