//! tests: J11006 nullable-override-is-one-signature
//! expect: none
//! verdict: javac 27.0.1.1 accept h=47fc1bfa26050ca7
// ===== file: org/jspecify/annotations/Nullable.java =====
package org.jspecify.annotations;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target(ElementType.TYPE_USE)
public @interface Nullable {}
// ===== file: Bi.java =====
import java.util.Collection;
import java.util.Map;
import java.util.Set;
import org.jspecify.annotations.Nullable;

abstract class ForwardingCollection<E extends @Nullable Object> implements Collection<E> {
    protected abstract Collection<E> delegate();

    @Override
    public boolean contains(@Nullable Object object) { return delegate().contains(object); }
}

abstract class ForwardingSet<E extends @Nullable Object> extends ForwardingCollection<E>
        implements Set<E> {
    @Override
    protected abstract Set<E> delegate();
}

abstract class Bi<K extends @Nullable Object, V> {
    Map<K, V> map;

    abstract class KeySet extends ForwardingSet<K> {
        @Override
        protected Set<K> delegate() { return map.keySet(); }

        @Override
        public boolean remove(Object key) {
            return contains(key);
        }
    }
}
