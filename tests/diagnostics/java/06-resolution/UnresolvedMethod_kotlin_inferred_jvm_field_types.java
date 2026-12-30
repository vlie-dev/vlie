//! release: 21
//! kotlin-module-name: probe
//! verdict: javac 27.0.1.1 reject h=366f8eabf4a1764d compiler.err.cant.resolve.location.args(compiler.misc.location,kindname.method)@72:22
// ===== file: main/p/Models.kt =====
// MODULE: :main ->
package p

class Entry(val path: String)

class Provider {
    fun all(): List<Entry> = emptyList()
    fun <T> read(key: Key<T>): T = TODO()
}

class Key<T>

class Unsafe {
    @JvmField var provider = Provider()
}

class Holder {
    companion object {
        @JvmField val logKey = Key<String?>()
    }
}
// ===== file: test/q/App.java =====
// MODULE: :test -> :main
package q;

import p.Unsafe;

class App {
    public Unsafe unsafe;
}
// ===== file: test/q/Assertions.java =====
// MODULE: :test -> :main
package q;

import java.util.List;
import java.util.function.Predicate;

class Assertions {
    static ObjectAssert assertThat(Object actual) { return null; }
    static <E> ListAssert<E> assertThat(List<? extends E> actual) { return null; }
    static StringAssert assertThat(String actual) { return null; }
}

class ObjectAssert {}

class ListAssert<E> {
    ListAssert<E> hasSize(int size) { return this; }
    ListAssert<E> anyMatch(Predicate<? super E> predicate) { return this; }
}

class StringAssert {
    StringAssert contains(String part) { return this; }
}
// ===== file: test/q/JavaAssertions.java =====
// MODULE: :test -> :main
package q;

import static q.Assertions.assertThat;

import p.Holder;

class JavaAssertions {
    void check(App app) {
        var values = app.unsafe.provider.all();
        assertThat(values).hasSize(5);
        assertThat(values).anyMatch(e -> e.getPath().equals("x"));
        assertThat(app.unsafe.provider.read(Holder.logKey)).contains("x");
        values.get(0).missing();
//      ^ J06005 missing-method-on-inferred-field-type
    }
}
