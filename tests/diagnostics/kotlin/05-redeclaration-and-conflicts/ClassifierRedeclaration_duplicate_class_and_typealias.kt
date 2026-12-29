//! verdict: kotlinc 2.4.20 reject h=7b7b63d763925545 CLASSIFIER_REDECLARATION@2:7 CLASSIFIER_REDECLARATION@4:11
class Box
   // ^^^ K05002 duplicate-class-and-typealias
typealias Box = Int
       // ^^^ K05002 duplicate-class-and-typealias
