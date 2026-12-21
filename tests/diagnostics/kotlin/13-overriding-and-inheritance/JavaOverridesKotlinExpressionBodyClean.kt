//! expect: none
// ===== file: k/Base.kt =====
package k

abstract class Base {
    protected open fun String.normalize() = replace("\r\n", "\n")

    protected open fun count() = 1

    protected open fun names() = listOf("a")

    open fun log(s: String) = println(s)
}
// ===== file: j/Dump.java =====
package j;

import java.util.List;
import k.Base;

class Dump extends Base {
    @Override
    protected String normalize(String str) {
        return str.trim();
    }

    @Override
    protected int count() {
        return 2;
    }

    @Override
    protected List<String> names() {
        return List.of("b");
    }

    @Override
    public void log(String s) {
    }
}
