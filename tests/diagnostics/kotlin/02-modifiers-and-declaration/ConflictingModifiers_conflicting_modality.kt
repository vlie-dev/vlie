//! verdict: kotlinc 2.4.20 reject h=f43dd9f33bc92b70 INCOMPATIBLE_MODIFIERS@2:1 INCOMPATIBLE_MODIFIERS@2:10 INCOMPATIBLE_MODIFIERS@4:1 INCOMPATIBLE_MODIFIERS@4:6
abstract final class BadAbstractFinal //~ K02010 conflicting-modality
      // ^^^^^ K02010 conflicting-modality
open final class BadOpenFinal //~ K02010 conflicting-modality
  // ^^^^^ K02010 conflicting-modality
