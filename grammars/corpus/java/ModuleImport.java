import module java.base;

// A module import declaration, final in Java 25 (JEP 511), imports every
// package java.base exports, so List and ArrayList need no import of their own.
class ModuleImport {
    List<String> names = new ArrayList<>();
}
