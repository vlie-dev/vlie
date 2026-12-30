//! tests: K11003 java-override-specialized-nullability
// ===== file: k/Contracts.kt =====
package k
interface Contract<T> {
    fun get(): T
    fun put(value: T)
}
interface NullableContract : Contract<String?>
typealias MaybeString = String?
interface AliasContract {
    fun alias(): MaybeString
    fun accept(value: MaybeString)
}
interface NullableVarargs {
    fun values(vararg xs: String?)
    fun strictValues(vararg xs: String)
}
// ===== file: j/StringList.java =====
package j;
public class StringList extends java.util.ArrayList<String> {
    @Override public boolean add(String value) { return super.add(value); }
}
// ===== file: j/Box.java =====
package j;
public class Box implements k.NullableContract, k.AliasContract, k.NullableVarargs {
    public String get() { return null; }
    public void put(String value) {}
    public String alias() { return null; }
    public void accept(String value) {}
    public void values(String... xs) {}
    public void strictValues(String... xs) {}
}
// ===== file: j/StringMap.java =====
package j;
public class StringMap extends java.util.HashMap<String, String> {
    @Override public String computeIfAbsent(String key,
        java.util.function.Function<? super String, ? extends String> f) {
        return super.computeIfAbsent(key, f);
    }
}
// ===== file: Use.kt =====
import j.Box
import j.StringList
import j.StringMap
import java.util.ArrayList
import java.util.HashMap

class SpecializedList : StringList() {
    init { add(null) }
}

class SpecializedBox : Box() {
    fun writes() {
        super.put(null)
        super.accept(null)
        super.values(null)
        strictValues(null) //~ K11003
    }
    fun reads() {
        val first: String = get() //~ K12001
        val second: String = alias() //~ K12001
    }
}

fun mapped(list: ArrayList<String>, map: HashMap<String, MutableList<Int>>, specialized: StringMap) {
    val a: String = list.get(0)
    map.computeIfAbsent("a") { mutableListOf() }.add(1)
    StringList().add(null)
    val value: String = specialized.computeIfAbsent("a") { "v" } //~ K46001
}

class StrictList : ArrayList<String>() {
    init { add(null) } //~ K12002
}
class NullableList : ArrayList<String?>() {
    init { add(null) }
}
