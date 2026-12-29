//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e20f755a2e9b5255
// ===== file: Rec.java =====
public record Rec(String label) {}
// ===== file: Color.java =====
public enum Color { RED }
// ===== file: JList.java =====
public abstract class JList extends java.util.AbstractList<String> {}
// ===== file: MyList.java =====
public class MyList extends java.util.AbstractList<String> {
    @Override public int size() { return 0; }
    @Override public String get(int index) { return ""; }
}
// ===== file: MySeq.java =====
public class MySeq implements CharSequence {
    @Override public int length() { return 0; }
    @Override public char charAt(int index) { return 'a'; }
    @Override public CharSequence subSequence(int start, int end) { return ""; }
}
// ===== file: MyMap.java =====
public class MyMap extends java.util.HashMap<String, String> {
    public int keys() { return 1; }
}
// ===== file: MyException.java =====
public class MyException extends RuntimeException {
    public int message() { return 1; }
}
// ===== file: MyEntry.java =====
public class MyEntry implements java.util.Map.Entry<String, String> {
    @Override public String getKey() { return ""; }
    @Override public String getValue() { return ""; }
    @Override public String setValue(String value) { return value; }
    public int key() { return 1; }
}
// ===== file: Use.kt =====
import java.util.concurrent.TimeUnit

val ordinal: String = ""
fun TimeUnit.number() { val read: Int = ordinal }

class Outer(val label: Int, val name: Int, val size: String) {
    fun Rec.text() { val read: String? = label }
    fun Color.text() { val read: String? = name }
    abstract inner class ListChild : JList() {
        fun count() { val read: Int = size }
    }
}

class ConcreteOuter {
    val size: String = ""
    val length: String = ""
    val values: Int = 0
    val keys: Set<String> = emptySet()
    val message: String? = ""
    val key: String? = ""

    fun MyList.count() { val read: Int = size }
    fun java.util.ArrayList<String>.count() { val read: Int = size }
    fun MySeq.count() { val read: Int = length }
    fun StringBuilder.count() { val read: Int = length }
    fun java.util.HashMap<String, String>.items() {
        val read: Collection<String>? = values
    }
    fun MyMap.items() {
        val read: Collection<String>? = values
        val readKeys: Set<String>? = keys
        val call: Int = keys()
    }
    fun MyException.description() {
        val read: String? = message
        val call: Int = message()
    }
    fun MyEntry.entryKey() {
        val read: String? = key
        val call: Int = key()
    }
}
