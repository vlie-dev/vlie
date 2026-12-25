;; SPDX-FileCopyrightText: 2026 Vlie Development Team
;; SPDX-License-Identifier: Apache-2.0

; Indentation for nvim-treesitter's `indentexpr`.

[
  (block)
  (class_body)
  (interface_body)
  (enum_body)
  (annotation_type_body)
  (constructor_body)
  (module_body)
  (record_pattern_body)
  (switch_block)
  (switch_block_statement_group)
  (array_initializer)
  (element_value_array_initializer)
  (argument_list)
  (annotation_argument_list)
  (formal_parameters)
] @indent.begin

["}" ")" "]"] @indent.branch @indent.end

[(line_comment) (block_comment)] @indent.auto
