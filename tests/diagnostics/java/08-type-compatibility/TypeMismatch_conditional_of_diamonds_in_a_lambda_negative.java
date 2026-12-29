//! tests: J08001 conditional-of-diamonds-takes-the-lambda-target
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ec8cca0839925512
import java.io.Serializable;
import java.util.ArrayList;
import java.util.Collection;
import java.util.Iterator;
import java.util.List;
import java.util.ListIterator;
import java.util.RandomAccess;

final class Fast<T> implements List<T>, RandomAccess, Serializable {
    Fast(Class<?> type, int capacity) {}

    public int size() { return 0; }
    public boolean isEmpty() { return true; }
    public boolean contains(Object o) { return false; }
    public Iterator<T> iterator() { return null; }
    public Object[] toArray() { return null; }
    public <E> E[] toArray(E[] a) { return a; }
    public boolean add(T t) { return false; }
    public boolean remove(Object o) { return false; }
    public boolean containsAll(Collection<?> c) { return false; }
    public boolean addAll(Collection<? extends T> c) { return false; }
    public boolean addAll(int i, Collection<? extends T> c) { return false; }
    public boolean removeAll(Collection<?> c) { return false; }
    public boolean retainAll(Collection<?> c) { return false; }
    public void clear() {}
    public T get(int i) { return null; }
    public T set(int i, T t) { return null; }
    public void add(int i, T t) {}
    public T remove(int i) { return null; }
    public int indexOf(Object o) { return -1; }
    public int lastIndexOf(Object o) { return -1; }
    public ListIterator<T> listIterator() { return null; }
    public ListIterator<T> listIterator(int i) { return null; }
    public List<T> subList(int from, int to) { return null; }
}

class Bag {
    private final ThreadLocal<List<Object>> local;

    Bag(boolean weak) {
        this.local = ThreadLocal.withInitial(() -> weak ? new ArrayList<>(16) : new Fast<>(String.class, 16));
    }
}
