//! expect: none
//! verdict: javac 27.0.1.1 accept h=398118d18eb76384
import java.util.function.IntSupplier;

class Use {
    private int own = 1;

    int use(String text) {
        enum Level implements IntSupplier {
            LOW(1), MIDDLE("two"), HIGH(3) {
                @Override int weight() { return super.weight() + super.ordinal() + ordinal(); }
            };

            private static final int BASE = 10;
            private final int value;
            private int read;

            Level(int value) { this.value = value; }
            Level(String text) { this(text.length()); }

            int weight() { return value * BASE + name().length(); }
            @Override public int getAsInt() { read++; return weight() + compareTo(LOW); }
            static Level next(Level level) {
                return switch (level) {
                    case LOW -> MIDDLE;
                    case MIDDLE -> HIGH;
                    case HIGH -> values()[0];
                };
            }
            enum Inner { ONE; Level level() { return Level.valueOf("LOW"); } }
        }
        int total = own + text.length();
        for (Level level : Level.values()) {
            total += Level.next(level).getAsInt() + level.value;
        }
        return total + Level.Inner.ONE.level().ordinal();
    }
}
