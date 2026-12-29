//! tests: J13008 class-file-supertypes-implemented
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f9181f6f2c7b00ba
import java.util.AbstractList;
import java.util.Iterator;

class Task implements Runnable, AutoCloseable {
    public void run() {}
    public void close() {}
}

class Letters extends AbstractList<String> {
    public String get(int index) { return "a"; }
    public int size() { return 1; }
}

class Once implements Iterable<String>, Comparable<Once> {
    public Iterator<String> iterator() { return java.util.List.of("a").iterator(); }
    public int compareTo(Once other) { return 0; }
}
