//! tests: J27022 boxed-component-unboxed-and-widened
//! preview: true
//! xlint: preview
//! verdict: javac 27.0.1.1 accept h=9b0265e502b7cf63 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@7:51 compiler.warn.preview.feature.use.plural(compiler.misc.feature.primitive.patterns,-)@9:51
class Points {
    record Box(Integer x) {}
    boolean wide(Box b) { return b instanceof Box(long l); }
//~^ J27022 boxed-component-unboxed-and-widened
    boolean real(Box b) { return b instanceof Box(double d); }
//~^ J27022 boxed-component-unboxed-and-widened
    boolean same(Box b) { return b instanceof Box(Integer i); }
    boolean wider(Box b) { return b instanceof Box(Number n); }
}
