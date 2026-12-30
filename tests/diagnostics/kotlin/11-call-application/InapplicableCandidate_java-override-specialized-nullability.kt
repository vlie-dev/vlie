//! verdict: kotlinc 2.5.0 reject h=9ed43bf6252090cf NULL_FOR_NONNULL_TYPE@77:22 NULL_FOR_NONNULL_TYPE@78:34 INITIALIZER_TYPE_MISMATCH@82:29 INITIALIZER_TYPE_MISMATCH@83:30 NULL_FOR_NONNULL_TYPE@88:28 NULL_FOR_NONNULL_TYPE@90:27 ARGUMENT_TYPE_MISMATCH@96:22 NULL_FOR_NONNULL_TYPE@97:22 NON_VARARG_SPREAD@104:28 NULL_FOR_NONNULL_TYPE@119:16
//! tests: K12002 java-override-vararg-element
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
interface PrimitiveVarargs {
    fun choose(vararg xs: Int): String
    fun choose(vararg xs: Int?): Boolean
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
// ===== file: j/FixedBox.java =====
package j;
public class FixedBox implements k.NullableVarargs {
    public void values(String[] xs) {}
    public void strictValues(String[] xs) {}
}
// ===== file: j/PrimitiveBox.java =====
package j;
public abstract class PrimitiveBox implements k.PrimitiveVarargs {
    public String choose(int... xs) { return ""; }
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
import j.FixedBox
import j.PrimitiveBox
import j.StringList
import j.StringMap
import k.NullableVarargs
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
        strictValues(null) //~ K12002 java-override-vararg-element
        super.strictValues("ok", null) //~ K12002 java-override-vararg-element
        super.values("ok", null)
    }
    fun reads() {
        val first: String = get() //~ K12001
        val second: String = alias() //~ K12001
    }
}

fun directVarargs(box: Box, contract: NullableVarargs) {
    box.strictValues("ok", null) //~ K12002 java-override-vararg-element
    box.values("ok", null)
    contract.strictValues(null) //~ K12002 java-override-vararg-element
    contract.values(null)
}

fun fixedArray(box: FixedBox) {
    box.strictValues(arrayOf("ok"))
    box.strictValues("ok") //~ K11003
    box.strictValues(null) //~ K12002 java-override-vararg-element
    box.values(arrayOf("ok", null))
}

class DerivedFixedBox : FixedBox() {
    fun writes() {
        super.strictValues(arrayOf("ok"))
        super.strictValues(*arrayOf("ok")) //~ K11008
    }
}

fun primitive(p: PrimitiveBox): String? = p.choose(1)
fun boxed(p: PrimitiveBox): Boolean = p.choose(null)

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
