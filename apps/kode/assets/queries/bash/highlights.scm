; Bash highlight query captures (compatible with tree-sitter and query_map)
(comment) @comment
(string) @string
(raw_string) @string
(ansi_c_string) @string
(number) @number
(function_definition name: (word) @function)
(variable_assignment name: (variable_name) @variable)
["if" "then" "else" "elif" "fi" "case" "in" "esac" "for" "while" "until" "do" "done" "function" "export" "local" "unset"] @keyword
