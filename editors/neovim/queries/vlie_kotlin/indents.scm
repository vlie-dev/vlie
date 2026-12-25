;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0

; Indentation for nvim-treesitter's `indentexpr`.

[
  (class_body)
  (enum_class_body)
  (function_body)
  (control_structure_body)
  (lambda_literal)
  (when_expression)
  (collection_literal)
  (value_arguments)
  (function_value_parameters)
  (primary_constructor)
  (indexing_suffix)
] @indent.begin

["}" ")" "]"] @indent.branch @indent.end

[(line_comment) (multiline_comment)] @indent.auto
