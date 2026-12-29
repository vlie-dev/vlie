//! tests: J06007 member-type-of-an-anonymous-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=764313ec14faa6f4
import java.util.Iterator;
import java.util.Map.Entry;

abstract class AbstractMapEntry<K, V> implements Entry<K, V> {
    public abstract K getKey();

    public abstract V getValue();

    public V setValue(V value) {
        throw new UnsupportedOperationException();
    }
}

class BiMap<K, V> {
    int modCount;

    static final class Node<K, V> {
        K key;
        V value;
    }

    Node<K, V> seek(Object key) {
        return null;
    }

    private abstract static class BiIterator<K, V, T> implements Iterator<T> {
        int expectedModCount;
        Node<K, V> toRemove;

        BiIterator(BiMap<K, V> map) {}

        public boolean hasNext() {
            return false;
        }

        public T next() {
            return output(null);
        }

        abstract T output(Node<K, V> node);
    }

    Iterator<Entry<K, V>> entryIterator() {
        int offset = 1;
        return new BiIterator<K, V, Entry<K, V>>(BiMap.this) {
            @Override
            Entry<K, V> output(Node<K, V> node) {
                return new MapEntry(node);
            }

            final class MapEntry extends AbstractMapEntry<K, V> {
                private Node<K, V> node;

                MapEntry(Node<K, V> node) {
                    this.node = node;
                }

                @Override
                public K getKey() {
                    return node.key;
                }

                @Override
                public V getValue() {
                    return node.value;
                }

                @Override
                public V setValue(V value) {
                    Node<K, V> found = seek(node.key);
                    expectedModCount = modCount + offset;
                    toRemove = found;
                    return new Holder().value;
                }
            }

            final class Holder {
                V value;
            }
        };
    }
}
