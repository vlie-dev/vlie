//! tests: J11001 applicable-record-and-object-calls
//! expect: none
//! verdict: javac 27.0.1.1 accept h=23d7e4cc8fd8618f
// ===== file: classpath/lib/lib/Binary.java =====
package lib;
public record Binary(int x) {}
// ===== file: Use.java =====
package demo;

record Point(int x, int y) {}
record Compact(int x) { Compact {} }
interface A {}
interface B {}
record Choice(int x) {
    Choice(int x) { this.x = x; }
    Choice() { this(0); }
    Choice(String s) { this(s.length()); }
}
record Box<T>(T value) {}
record Values(int... xs) { Values {} }
class Use {
    private record Nested(int x) {}
    <T> void calls(int[] arr, T t, java.util.List<?> list, Object obj) throws InterruptedException {
        record Local(int x) {}
        class Plain {}
        record Key<K>(K value) { Key {} }
        class Hidden { private Hidden(int x) {} }
        new Point(1, 2);
        new Compact(1);
        new Choice(1);
        new Choice();
        new Choice("x");
        new Nested(1);
        new Values();
        new Values(1, 2);
        new Values(arr);
        new Box<String>("ok");
        Box<Integer> box = new Box<>(1);
        new Local(1);
        new Key<String>("ok");
        Key<Integer> key = new Key<>(1);
        new lib.Binary(1);
        new Plain();
        new Hidden(1);
        arr.equals(obj);
        int[] copy = arr.clone();
        Class<? extends int[]> type = arr.getClass();
        arr.wait(1L);
        t.notify();
        list.get(0).hashCode();
        ((A & B) obj).toString();
    }
}
