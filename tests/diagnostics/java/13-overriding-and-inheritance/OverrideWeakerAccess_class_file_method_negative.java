//! tests: J13005 class-file-method-kept-or-widened
//! expect: none
//! verdict: javac 27.0.1.1 accept h=98a5b5d9e3ee8352
import java.util.ArrayList;
interface Ordered extends Comparable<Ordered> {
    int compareTo(Ordered other);
    String toString();
}
class Copyable implements Cloneable {
    public Object clone() { return null; }
    public String toString() { return ""; }
    int hashCode(int seed) { return seed; }
    static String valueOf() { return ""; }
}
class Names extends ArrayList<String> {
    public boolean add(String s) { return true; }
}
