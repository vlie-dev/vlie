//! tests: J06007 known-supertype
//! expect: none
//! verdict: javac 25.0.5 accept h=bbf00278986cd36e
import java.util.AbstractList;

class Base {
    static class Nested {}

    interface Contract {}
}

class Outer extends Base {
    class Inner extends Nested implements Contract {}

    static class First extends Second {}

    static class Second extends Later {}

    static class Generic<T extends Number> extends AbstractList<T> {
        public T get(int index) {
            return null;
        }

        public int size() {
            return 0;
        }
    }
}

class Later {}
