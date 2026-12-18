defmodule Warehouse.Catalog do
  @moduledoc """
  Supervisable product inventory with atomic reservations and rollback.
  """
  use GenServer

  @type sku :: String.t()
  @type quantity :: non_neg_integer()
  @type stock :: %{sku() => quantity()}
  @type reservation :: %{items: stock(), created_at: DateTime.t()}

  defstruct stock: %{}, reservations: %{}, sequence: 0

  @spec start_link(stock()) :: GenServer.on_start()
  def start_link(initial_stock) when is_map(initial_stock) do
    GenServer.start_link(__MODULE__, initial_stock, name: __MODULE__)
  end

  @spec reserve(stock()) :: {:ok, integer()} | {:error, term()}
  def reserve(items), do: GenServer.call(__MODULE__, {:reserve, items})

  @spec cancel(integer()) :: :ok | {:error, :not_found}
  def cancel(id), do: GenServer.call(__MODULE__, {:cancel, id})

  @spec snapshot() :: stock()
  def snapshot, do: GenServer.call(__MODULE__, :snapshot)

  def restock(sku, quantity) when quantity > 0,
    do: GenServer.cast(__MODULE__, {:restock, sku, quantity})

  @impl true
  def init(initial_stock) do
    {:ok, %__MODULE__{stock: initial_stock}}
  end

  @impl true
  def handle_call(:snapshot, _from, state) do
    {:reply, state.stock, state}
  end

  def handle_call({:reserve, items}, _from, state) do
    with :ok <- validate_items(items),
         :ok <- ensure_available(items, state.stock) do
      id = state.sequence + 1
      reservation = %{items: items, created_at: DateTime.utc_now()}

      updated_stock = Enum.reduce(items, state.stock, fn {sku, amount}, stock ->
        Map.update!(stock, sku, &(&1 - amount))
      end)

      updated = %{state |
        stock: updated_stock,
        reservations: Map.put(state.reservations, id, reservation),
        sequence: id}

      {:reply, {:ok, id}, updated}
    else
      {:error, reason} -> {:reply, {:error, reason}, state}
    end
  end

  def handle_call({:cancel, id}, _from, state) do
    case Map.pop(state.reservations, id) do
      {nil, _reservations} ->
        {:reply, {:error, :not_found}, state}

      {%{items: items}, remaining} ->
        stock = Enum.reduce(items, state.stock, fn {sku, amount}, acc ->
          Map.update(acc, sku, amount, &(&1 + amount))
        end)

        {:reply, :ok, %{state | stock: stock, reservations: remaining}}
    end
  end

  @impl true
  def handle_cast({:restock, sku, quantity}, state) do
    updated = update_in(state.stock[sku], fn previous -> (previous || 0) + quantity end)
    {:noreply, updated}
  end

  defp validate_items(items) when is_map(items) and map_size(items) > 0 do
    if Enum.all?(items, fn {sku, amount} -> is_binary(sku) and is_integer(amount) and amount > 0 end),
      do: :ok,
      else: {:error, :invalid_items}
  end

  defp validate_items(_), do: {:error, :invalid_items}

  defp ensure_available(items, stock) do
    case Enum.find(items, fn {sku, amount} -> Map.get(stock, sku, 0) < amount end) do
      nil -> :ok
      {sku, amount} -> {:error, {:insufficient_stock, sku, amount}}
    end
  end
end

defmodule Warehouse.Report do
  @moduledoc false
  alias Warehouse.Catalog

  @default_threshold 12

  def low_stock(threshold \\ @default_threshold) do
    Catalog.snapshot()
    |> Enum.filter(fn {_sku, amount} -> amount < threshold end)
    |> Enum.sort_by(fn {_sku, amount} -> amount end)
    |> Enum.map(fn {sku, amount} -> "#{sku}: #{amount} remaining" end)
  end

  def demo do
    {:ok, _pid} = Catalog.start_link(%{"A-15" => 30, "B-9" => 7, "仓库-C" => 10})

    with {:ok, id} <- Catalog.reserve(%{"A-15" => 19, "B-9" => 2}),
         report when is_list(report) <- low_stock() do
      IO.puts("""
      Reservation #{id}
      Low stock: #{Enum.join(report, ", ")}
      """)
      Catalog.cancel(id)
    else
      {:error, reason} -> IO.inspect(reason, label: "reservation error")
    end
  end
end
