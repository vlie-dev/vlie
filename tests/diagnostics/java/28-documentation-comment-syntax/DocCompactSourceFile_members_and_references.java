//! tests: J28019 compact-source-and-annotation-decl
//! tests: J28021 record-static-field-tags-only
//! tests: J28023 compact-source-first-member
//! xlint: -Xdoclint
//! verdict: javac 27.0.1.1 reject h=f783df9db48cba7d compiler.err.dc.ref.not.found@9:9 compiler.warn.dc.missing.comment@14:6 compiler.warn.dc.missing.comment@18:2 compiler.warn.dc.empty.main.description@26:9
/**
 * Entry helper.
 * @see #main()
 * @see #missingEntry()
 */
//~^^ J28023 compact-source-first-member
void helper() {}

void undocumentedTopLevel() {}
//~^ J28019 compact-source-and-annotation-decl

@Deprecated
@interface UndocumentedAnnotation {}
//~^ J28019 compact-source-and-annotation-decl

/**
 * Sample record.
 * @param count value
 */
record Sample(int count) {
    /** @since 1.0 */
    //~^ J28021 record-static-field-tags-only
    static final int TAG_ONLY = 1;
}

/** Main entry. */
void main() {}
