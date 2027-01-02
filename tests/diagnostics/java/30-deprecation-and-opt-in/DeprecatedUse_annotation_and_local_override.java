//! tests: J30001 annotation-for-removal-use
//! tests: J30002 annotation-use-and-local-override
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=fe616bda72ce7947 compiler.warn.has.been.deprecated@25:2 compiler.warn.has.been.deprecated.for.removal@27:2 compiler.warn.has.been.deprecated@29:2 compiler.warn.has.been.deprecated@34:18 compiler.warn.has.been.deprecated@36:18
@Deprecated
@interface OldMark {}

@Deprecated(forRemoval = true)
@interface GoneMark {}

@Deprecated
class OldContainer {
    @interface NestedMark {}
}

class LegacyBase {
    @Deprecated
    void legacy() {}

    /** @deprecated Replaced. */
    @SuppressWarnings("dep-ann")
    void docLegacy() {}
}

@OldMark
//~^ J30002 annotation-use-and-local-override
@GoneMark
//~^ J30001 annotation-for-removal-use
@OldContainer.NestedMark
//~^ J30002 annotation-use-and-local-override
class DeprecatedAnnotationAndLocalOverride {
    void check() {
        class LocalSub extends LegacyBase {
            void legacy() {}
            //~^ J30002 annotation-use-and-local-override
            void docLegacy() {}
            //~^ J30002 annotation-use-and-local-override
        }
    }

    static class ShadowScope {
        @interface Deprecated {}

        void checkShadow() {
            class ShadowedHolder {
                @Deprecated
                void custom() {}
            }
            class ShadowedSub extends ShadowedHolder {
                void custom() {}
            }
        }
    }
}
