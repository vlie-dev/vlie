//! xlint: this-escape
//! tests: J24011 enhanced-for-on-this
//! verdict: javac 27.0.1.1 accept h=b448fa259507bc5b compiler.warn.possible.this.escape@9:33 compiler.warn.possible.this.escape@19:33
import java.util.Iterator;

public class PossibleThisEscape_enhanced_for {
    public static class HasNext implements Iterable<Object>, Iterator<Object> {
        public HasNext() {
            for (Object value : this) {}
//                              ^^^^ J24011 enhanced-for-on-this
        }
        public final Iterator<Object> iterator() { return this; }
        public boolean hasNext() { return false; }
        public final Object next() { return null; }
    }

    public static class Next implements Iterable<Object>, Iterator<Object> {
        public Next() {
            for (Object value : this) {}
//                              ^^^^ J24011 enhanced-for-on-this
        }
        public final Iterator<Object> iterator() { return this; }
        public final boolean hasNext() { return false; }
        public Object next() { return null; }
    }

    public static class Safe implements Iterable<Object>, Iterator<Object> {
        public Safe() {
            for (Object value : this) {}
        }
        public final Iterator<Object> iterator() { return this; }
        public final boolean hasNext() { return false; }
        public final Object next() { return null; }
    }
}
