//! tests: J06007 member-type-inherited-by-an-anonymous-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=61f4a3ba1e6b0547
import java.util.AbstractSet;
import java.util.Collections;
import java.util.Iterator;
import java.util.Set;

abstract class ForwardingMap<K> {
    protected class StandardKeySet extends AbstractSet<K> {
        @Override
        public Iterator<K> iterator() {
            return Collections.emptyIterator();
        }

        @Override
        public int size() {
            return 0;
        }
    }

    public abstract Set<K> keySet();
}

abstract class Scheduled {
    protected abstract static class CustomScheduler {
        protected static final class Schedule {
            Schedule(long delay) {}
        }

        protected abstract Schedule next();
    }

    protected abstract CustomScheduler scheduler();
}

class Uses {
    static ForwardingMap<String> keys() {
        return new ForwardingMap<String>() {
            @Override
            public Set<String> keySet() {
                return new StandardKeySet();
            }
        };
    }

    static Scheduled service() {
        return new Scheduled() {
            @Override
            protected CustomScheduler scheduler() {
                return new CustomScheduler() {
                    @Override
                    protected Schedule next() {
                        return new Schedule(1L);
                    }
                };
            }
        };
    }

    static Object local() {
        class Outer {
            class Inner {}
        }
        return new Outer().new Inner();
    }
}
