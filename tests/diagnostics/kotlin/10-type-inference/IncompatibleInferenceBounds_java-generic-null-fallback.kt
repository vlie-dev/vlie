//! tests: K10004 java-generic-null-fallback
//! verdict: kotlinc 2.4.20 reject h=8aacfec85687b942 ARGUMENT_TYPE_MISMATCH@20:22
// ===== file: zzrepro/G.java =====
package zzrepro;

public class G {
    public static class Key<T> {}
    public static class Props {
        public <T> T value(Key<T> key, T fallback, boolean flag) { return fallback; }
    }
}
// ===== file: c09/Use.kt =====
package c09
import zzrepro.G

fun use(props: G.Props, key: G.Key<Int>, base: Int): Int =
    props.value(key, null, false) ?: props.value(key, base, false)

fun incompatible(props: G.Props, key: G.Key<Int>) {
    props.value(key, "wrong", false) //~ K10004
}
