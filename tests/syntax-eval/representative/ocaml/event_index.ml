module type KEY = sig
  type t
  val compare : t -> t -> int
  val show : t -> string
end

module EventIndex (Key : KEY) = struct
  module M = Map.Make (Key)

  type severity = Debug | Info | Warning | Critical
  type event = {
    timestamp : float;
    source : string;
    message : string;
    severity : severity;
    tags : string list;
  }

  type t = event list M.t

  let empty = M.empty
  let count index =
    M.fold (fun _ events total -> List.length events + total) index 0

  let insert key event index =
    M.update key (function
      | None -> Some [event]
      | Some events -> Some (event :: events)) index

  let all index =
    M.fold (fun key events acc ->
      List.rev_append (List.map (fun event -> (key, event)) events) acc)
      index []

  let filter predicate index =
    M.filter_map (fun _ events ->
      match List.filter predicate events with
      | [] -> None
      | filtered -> Some filtered) index

  let between first last index =
    M.filter (fun key _ ->
      Key.compare key first >= 0 && Key.compare key last <= 0) index

  let severity_rank = function
    | Debug -> 0
    | Info -> 1
    | Warning -> 2
    | Critical -> 3

  let severity_name = function
    | Debug -> "debug" | Info -> "info" | Warning -> "warning" | Critical -> "error"

  let parse_severity value =
    match String.lowercase_ascii value with
    | "debug" -> Ok Debug
    | "info" -> Ok Info
    | "warning" | "warn" -> Ok Warning
    | "error" -> Ok Critical
    | other -> Error ("unknown severity: " ^ other)

  let parse_line line =
    match String.split_on_char ';' line with
    | [timestamp; source; raw_severity; message] ->
        begin match float_of_string_opt timestamp, parse_severity raw_severity with
        | Some time, Ok severity -> Ok { timestamp = time; source; severity;
                                         message; tags = [] }
        | None, _ -> Error "invalid timestamp"
        | _, Error reason -> Error reason
        end
    | _ -> Error "expected four columns"

  let top ?(limit = 10) index =
    let events = all index in
    let by_severity (_, a) (_, b) =
      let rank = Int.compare (severity_rank b.severity) (severity_rank a.severity) in
      if rank = 0 then Float.compare b.timestamp a.timestamp else rank
    in
    let rec take n = function
      | _ when n <= 0 -> []
      | [] -> []
      | x :: xs -> x :: take (n - 1) xs
    in
    take limit (List.sort by_severity events)

  let print_event (key, event) =
    Printf.printf "%s [%s] %.2f %s — %s\n"
      (Key.show key) (severity_name event.severity) event.timestamp
      event.source event.message
end

module StringKey = struct
  type t = string
  let compare = String.compare
  let show value = value
end

module Logs = EventIndex (StringKey)

let demo () =
  let lines = [
    "1.0;north;info;startup";
    "2.5;south;warn;Débit faible";
    "3.0;north;error;link lost";
  ] in
  let index =
    List.fold_left (fun acc line ->
      match Logs.parse_line line with
      | Ok event -> Logs.insert event.source event acc
      | Error reason ->
          Printf.eprintf "Skipping line: %s\n" reason; acc)
      Logs.empty lines
  in
  Printf.printf "Stored events: %d\n" (Logs.count index);
  Logs.top ~limit:5 index |> List.iter Logs.print_event

let () = demo ()
