//! tests: K13007 java-generic-method-return
//! verdict: kotlinc 2.4.20 reject h=6ad650ea56eafa79 RETURN_TYPE_MISMATCH_ON_OVERRIDE@29:39
// ===== file: p/Readable.java =====
package p;

public interface Readable {
    <T> T get(int index, Class<T> type);
    <T> T get(String name, Class<T> type);
    <T> T[] array(Class<T> type);
}
// ===== file: Row.kt =====
import java.lang.reflect.AnnotatedElement

class Row : p.Readable {
    override fun <T : Any?> get(index: Int, type: Class<T>): T? = null
    override fun <T : Any?> get(name: String, type: Class<T>): T? = null
    override fun <T> array(type: Class<T>): Array<T?>? = null
}

abstract class Element : AnnotatedElement {
    override fun <T : Annotation> getAnnotation(annotationClass: Class<T>): T? = null
}

interface KotlinReadable {
    fun <T> get(index: Int): T
}

class KotlinRow : KotlinReadable {
    override fun <T> get(index: Int): T? = null
    //               ^^^ K13007
}
