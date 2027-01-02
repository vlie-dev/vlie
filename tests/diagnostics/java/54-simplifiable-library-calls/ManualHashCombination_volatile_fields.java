//! enable: J54006
//! verdict: javac 27.0.1.1 accept h=153d943607314ead
import java.util.Objects;

class ManualHashCombinationVolatileFields {
    volatile int count;
    volatile String label;
    volatile long stamp;

    @Override
    public int hashCode() {
        int result = 1; //~ J54006 hash-fold
        result = 31 * result + count;
        result = 31 * result + Objects.hashCode(label);
        result = 31 * result + Long.hashCode(stamp);
        return result;
    }

    static class NullGuardedVolatile {
        int count;
        volatile String label;

        @Override
        public int hashCode() {
            int result = 1;
            result = 31 * result + count;
            result = 31 * result + (label != null ? label.hashCode() : 0);
            return result;
        }
    }

    static class NullGuardedVolatileMixed {
        int count;
        volatile String label;

        @Override
        public int hashCode() {
            int result = 1;
            result = 31 * result + count;
            result = 31 * result + (null == label ? 0 : this.label.hashCode());
            return result;
        }
    }
}
