//! verdict: javac 27.0.1.1 reject h=e7afaebe5cb771ec compiler.err.ref.ambiguous@68:9
package org.postgresql.jdbc;

// An anonymous or local subclass overriding a generic superclass method
// deduplicates against the overridden superclass declaration.
public final class AnonymousGenericOverrideNotAmbiguous {
    public interface ArrayEncoder<A> {
        byte[] toBinaryRepresentation(Object connection, A array, int oid);
    }

    private abstract static class AbstractArrayEncoder<A> implements ArrayEncoder<A> {
        int countNulls(A array) {
            return 0;
        }
    }

    private static final AbstractArrayEncoder<String[]> STRING_ARRAY = new AbstractArrayEncoder<String[]>() {
        @Override
        int countNulls(String[] array) {
            return 1;
        }

        @Override
        public byte[] toBinaryRepresentation(Object connection, String[] array, int oid) {
            return new byte[] { (byte) (countNulls(array) > 0 ? 1 : 0) };
        }
    };

    int localOverride(String[] arr) {
        class LocalEncoder extends AbstractArrayEncoder<String[]> {
            @Override
            int countNulls(String[] array) {
                return 2;
            }

            @Override
            public byte[] toBinaryRepresentation(Object connection, String[] array, int oid) {
                return new byte[] { (byte) countNulls(array) };
            }
        }
        return new LocalEncoder().countNulls(arr);
    }

    static class T {}

    <T> int shadowedBodyTypeParam(T value) {
        AbstractArrayEncoder<T> enc = new AbstractArrayEncoder<T>() {
            @Override
            int countNulls(T array) {
                return 3;
            }

            @Override
            public byte[] toBinaryRepresentation(Object connection, T array, int oid) {
                return new byte[] { (byte) countNulls(array) };
            }
        };
        return enc.toBinaryRepresentation(null, value, 0).length;
    }

    interface Left {}
    interface Right {}
    static class Both implements Left, Right {}
    static void pick(Left l) {}
    static void pick(Right r) {}

    void ambiguous(Both both) {
        pick(both); //~ J11006
    }
}
