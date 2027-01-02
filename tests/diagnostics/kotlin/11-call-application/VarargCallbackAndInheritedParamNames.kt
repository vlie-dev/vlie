//! verdict: kotlinc 2.5.0 reject h=baee100a1525c36f NAME_FOR_AMBIGUOUS_PARAMETER@48:16 NAME_FOR_AMBIGUOUS_PARAMETER@49:16 NAME_FOR_AMBIGUOUS_PARAMETER@50:16 NAME_FOR_AMBIGUOUS_PARAMETER@51:16
// ===== file: m/JavaImpls.java =====
package m;

public class JavaImpls {
    public interface JBase {
        void process(String x);
    }
    public static class BaseFirst implements JBase, KSub {
        @Override public void process(String x) {}
    }
    public static class SubFirst implements KSub, JBase {
        @Override public void process(String x) {}
    }
    public static class ThreeOrderOne implements KBaseA, KUnrelatedB, KSubA {
        @Override public void process(String x, int y) {}
    }
    public static class ThreeOrderTwo implements KSubA, KUnrelatedB, KBaseA {
        @Override public void process(String x, int y) {}
    }
}
// ===== file: m/Use.kt =====
package m

interface KSub : JavaImpls.JBase { override fun process(subName: String) }

interface KBaseA { fun process(baseA: String, shared: Int) }
interface KSubA : KBaseA { override fun process(subA: String, shared: Int) }
interface KUnrelatedB { fun process(otherB: String, shared: Int) }

fun over(vararg xs: Array<(Int) -> Int>): Int = 0
fun over(f: (Int) -> Int): String = f(1).toString()

fun testVarargAndInheritedNames(
    arr: Array<String>,
    bf: JavaImpls.BaseFirst,
    sf: JavaImpls.SubFirst,
    t1: JavaImpls.ThreeOrderOne,
    t2: JavaImpls.ThreeOrderTwo,
) {
    fun localSink(vararg items: Array<String>) {}
    localSink(arr)
    val s: String = over { it + 1 }
    bf.process(subName = s)
    sf.process(subName = s)
    t1.process("a", shared = 1)
    t2.process("a", shared = 2)
    t1.process(subA = "a", shared = 1) //~ K11004
    t2.process(subA = "a", shared = 2) //~ K11004
    t1.process(otherB = "a", shared = 1) //~ K11004
    t2.process(otherB = "a", shared = 2) //~ K11004
}
