type method_ = Get | Post | Put | Delete

type request = {
  meth : method_;
  path : string;
  headers : (string * string) list;
  body : string;
}

type response = { status : int; body : string }
type handler = request -> (string * string) list -> response
type route = { meth : method_; pattern : string list; handler : handler }

let respond status body = { status; body }
let method_name = function Get -> "GET" | Post -> "POST" | Put -> "PUT" | Delete -> "DELETE"

let segments path =
  path |> String.split_on_char '/'
       |> List.filter (fun segment -> String.length segment > 0)

let rec bind pattern actual captures =
  match pattern, actual with
  | [], [] -> Some (List.rev captures)
  | key :: keys, value :: values when String.starts_with ~prefix:":" key ->
      let name = String.sub key 1 (String.length key - 1) in
      bind keys values ((name, value) :: captures)
  | key :: keys, value :: values when key = value -> bind keys values captures
  | _ -> None

module Router = struct
  type t = route list
  let empty = []

  let register meth path handler routes =
    let pattern = segments path in
    { meth; pattern; handler } :: routes

  let dispatch routes request =
    let actual = segments request.path in
    let rec find = function
      | [] -> respond 404 "Route not found"
      | route :: remaining when route.meth = request.meth ->
          begin match bind route.pattern actual [] with
          | Some captures -> route.handler request captures
          | None -> find remaining
          end
      | _ :: remaining -> find remaining
    in
    find (List.rev routes)
end

let with_required_header key handler request parameters =
  match List.assoc_opt key request.headers with
  | None -> respond 400 ("Missing header: " ^ key)
  | Some _value -> handler request parameters

let health _request _ = respond 200 "ready"
let order request parameters =
  match List.assoc_opt "id" parameters with
  | Some id -> respond 200 (Printf.sprintf "Order %s / %s" id (method_name request.meth))
  | None -> respond 400 "Missing order ID"

let router =
  Router.empty
  |> Router.register Get "/health" health
  |> Router.register Get "/orders/:id" (with_required_header "x-trace" order)

let examples = [
  { meth = Get; path = "/health"; headers = []; body = "" };
  { meth = Get; path = "/orders/青"; headers = [ "x-trace", "fixture" ]; body = "" };
  { meth = Get; path = "/orders/42"; headers = []; body = "" };
]

let () =
  List.iter (fun request ->
    let result = Router.dispatch router request in
    Printf.printf "%s %s => %d %s\n"
      (method_name request.meth) request.path result.status result.body) examples
