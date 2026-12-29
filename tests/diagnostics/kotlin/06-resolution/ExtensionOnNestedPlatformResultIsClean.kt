//! verdict: kotlinc 2.4.20 accept h=12473bacf085d8aa
// ===== file: classpath/proto/demo/DescriptorProtos.java =====
package demo;

public final class DescriptorProtos {
    public static final class DescriptorProto {
        public String getName() { return ""; }
    }
}
// ===== file: classpath/proto/demo/Descriptors.java =====
package demo;

public final class Descriptors {
    public static final class Descriptor {
        public DescriptorProtos.DescriptorProto toProto() { return null; }
    }

    public static final class FieldDescriptor {
        public enum JavaType { INT }
        public JavaType getJavaType() { return JavaType.INT; }
    }
}
// ===== file: Use.kt =====
import demo.DescriptorProtos.DescriptorProto
import demo.Descriptors.Descriptor
import demo.Descriptors.FieldDescriptor
import demo.Descriptors.FieldDescriptor.JavaType

val DescriptorProto.label: String get() = name
val JavaType.label: String get() = name
val StringBuilder.marker: Int get() = length
val Descriptor.label get() = toProto().label //~ K46001

fun direct(p: DescriptorProto): String = p.label
fun byMethod(p: Descriptor): String = p.toProto().label //~ K46001
fun byGetter(p: FieldDescriptor): String = p.javaType.label //~ K46001
fun typedReturn(p: Descriptor): String {
    val result: DescriptorProto = p.toProto() //~ K46001
    return result.label
}
fun ordinaryReturn(builder: StringBuilder): Int = builder.append("x").marker //~ K46001
