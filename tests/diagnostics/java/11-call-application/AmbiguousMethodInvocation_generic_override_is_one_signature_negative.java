//! tests: J11006 generic-override-is-one-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=09121bb89a7393b7
// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
public @interface Nullable {}
// ===== file: Copies.java =====
import java.lang.annotation.Annotation;
import java.util.AbstractCollection;
import java.util.Iterator;
import org.jspecify.annotations.Nullable;

abstract class FrozenCollection<E> extends AbstractCollection<E> {
    @Override
    public final <T extends @Nullable Object> T[] toArray(T[] other) {
        return other;
    }
}

abstract class FrozenList<E> extends FrozenCollection<E> implements java.util.List<E> {}

class Copies {
    static Annotation[] annotations(FrozenList<Annotation> list) {
        return list.toArray(new Annotation[0]);
    }

    static Iterator<Annotation> unused(FrozenList<Annotation> list) {
        return list.iterator();
    }
}
