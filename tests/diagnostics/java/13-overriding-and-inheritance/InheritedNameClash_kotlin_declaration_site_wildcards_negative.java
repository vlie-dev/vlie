//! kotlin-module-name: example
//! tests: J13023 kotlin-declaration-site-wildcards
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fa24c83b68e2b970
// ===== file: example/Factory.kt =====
package example

import java.lang.reflect.Type

open class OpenArg
class FinalArg
enum class Color { RED }
class BoxOut<out T>
class BoxIn<in T>

interface Factory {
    fun create(type: Type, annotations: Set<Annotation>): Any?
    fun acceptNumbers(items: List<Number>)
    fun acceptOut(box: BoxOut<OpenArg>)
    fun acceptOutFinal(box: BoxOut<FinalArg>)
    fun acceptOutEnum(box: BoxOut<Color>)
    fun acceptIn(box: BoxIn<FinalArg>)
    fun acceptComparable(c: Comparable<String>)
    fun acceptMap(m: Map<Number, Number>)
    fun acceptEntry(e: Map.Entry<Number, Number>)
    @JvmSuppressWildcards
    fun createSuppressed(annotations: Set<Annotation>)
}

@JvmSuppressWildcards(false)
interface UnsuppressedReturnApi {
    fun nestedLists(): List<List<Number>>
    val propLists: List<Number>
}
// ===== file: example/JavaFactory.java =====
package example;

import java.lang.annotation.Annotation;
import java.lang.reflect.Type;
import java.util.List;
import java.util.Map;
import java.util.Set;

public final class JavaFactory implements Factory, UnsuppressedReturnApi {
    @Override
    public Object create(Type type, Set<? extends Annotation> annotations) {
        return null;
    }

    @Override
    public void acceptNumbers(List<? extends Number> items) {}

    @Override
    public void acceptOut(BoxOut<? extends OpenArg> box) {}

    @Override
    public void acceptOutFinal(BoxOut<FinalArg> box) {}

    @Override
    public void acceptOutEnum(BoxOut<? extends Color> box) {}

    @Override
    public void acceptIn(BoxIn<? super FinalArg> box) {}

    @Override
    public void acceptComparable(Comparable<? super String> c) {}

    @Override
    public void acceptMap(Map<Number, ? extends Number> m) {}

    @Override
    public void acceptEntry(Map.Entry<? extends Number, ? extends Number> e) {}

    @Override
    public void createSuppressed(Set<Annotation> annotations) {}

    @Override
    public List<? extends List<? extends Number>> nestedLists() {
        return List.of();
    }

    @Override
    public List<? extends Number> getPropLists() {
        return List.of();
    }
}
