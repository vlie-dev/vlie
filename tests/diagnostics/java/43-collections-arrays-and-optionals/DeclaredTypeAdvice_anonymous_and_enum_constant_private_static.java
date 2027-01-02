//! enable: J43001, J43002
//! verdict: javac 27.0.1.1 accept h=8a73eb3150748ceb
import java.util.List;
import java.util.Map;
import java.util.Optional;
import java.util.function.Consumer;
import java.util.function.Supplier;

interface SourceContract {
    void acceptSource(Optional<String> value); //~ J43001 optional-field-or-parameter

    List<String> sourceItems();
}

class AnonymousAndEnumConstantPrivateStatic {
    Object anon = new Object() {
        private void privateParam(Optional<String> value) {} //~ J43001 optional-field-or-parameter

        static void staticParam(Optional<String> value) {} //~ J43001 optional-field-or-parameter

        private List<String> privateNull() {
            return null; //~ J43002 returns-null-for-container
        }

        static List<String> staticNull() {
            return null; //~ J43002 returns-null-for-container
        }

        public void plainPublicParam(Optional<String> value) {} //~ J43001 optional-field-or-parameter

        public List<String> plainPublicNull() {
            return null; //~ J43002 returns-null-for-container
        }

        static class SameName implements Supplier<List<String>>, Consumer<Optional<String>> {
            public List<String> get() {
                return null;
            }

            public void accept(Optional<String> value) {}
        }

        void hostMethod() {
            class SameName {
                public List<String> get() {
                    return null; //~ J43002 returns-null-for-container
                }

                public void accept(Optional<String> value) {} //~ J43001 optional-field-or-parameter

                class InnerMember {
                    public List<String> get() {
                        return null; //~ J43002 returns-null-for-container
                    }

                    public void accept(Optional<String> value) {} //~ J43001 optional-field-or-parameter
                }
            }
        }
    };

    SourceContract anonSourceOverride = new SourceContract() {
        public void acceptSource(Optional<String> value) {}

        public List<String> sourceItems() {
            return null; //~ J43002 returns-null-for-container
        }
    };

    Supplier<List<String>> anonLibrarySupplier = new Supplier<List<String>>() {
        public List<String> get() {
            return null;
        }
    };

    Consumer<Optional<String>> anonLibraryConsumer = new Consumer<Optional<String>>() {
        public void accept(Optional<String> value) {}
    };

    enum Kind {
        ITEM {
            private void privateParam(Optional<String> value) {} //~ J43001 optional-field-or-parameter

            static void staticParam(Optional<String> value) {} //~ J43001 optional-field-or-parameter

            private Map<String, String> privateNull() {
                return null; //~ J43002 returns-null-for-container
            }

            static Map<String, String> staticNull() {
                return null; //~ J43002 returns-null-for-container
            }

            public void plainEnumParam(Optional<String> value) {} //~ J43001 optional-field-or-parameter

            public List<String> plainEnumNull() {
                return null; //~ J43002 returns-null-for-container
            }

            public void enumOverrideParam(Optional<String> value) {}

            public List<String> enumOverrideNull() {
                return null; //~ J43002 returns-null-for-container
            }
        };

        abstract void enumOverrideParam(Optional<String> value); //~ J43001 optional-field-or-parameter

        abstract List<String> enumOverrideNull();
    }
}
