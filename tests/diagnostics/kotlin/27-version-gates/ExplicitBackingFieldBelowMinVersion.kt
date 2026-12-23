//! language-version: 2.3
//! verdict: kotlinc 2.4.20 reject h=2f70ecad34295a65 UNSUPPORTED_FEATURE@5:9
class Names {
    val all: Any
        field = "none" //~ K27014 backing-field-without-opt-in
}
