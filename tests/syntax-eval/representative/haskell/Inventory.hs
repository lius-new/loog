{-# LANGUAGE DeriveFunctor #-}
{-# LANGUAGE NamedFieldPuns #-}
{-# LANGUAGE OverloadedStrings #-}

module Main where

import Control.Monad (foldM)
import Data.List (sortOn)
import qualified Data.Map.Strict as M
import qualified Data.Text as T
import qualified Data.Text.IO as T
import Data.Time (UTCTime, getCurrentTime)

newtype SKU = SKU T.Text deriving (Eq, Ord, Show)
newtype Quantity = Quantity Int deriving (Eq, Ord, Show)

data Product = Product
  { sku :: SKU
  , title :: T.Text
  , quantity :: Quantity
  , active :: Bool
  } deriving (Show)

data Event
  = Register Product
  | Receive SKU Quantity
  | Ship SKU Quantity
  | Archive SKU
  deriving (Show)

data InventoryError = Duplicate SKU | Missing SKU | Insufficient SKU | InvalidQuantity
  deriving (Eq, Show)

data Journal a = Journal
  { revision :: Int
  , payload :: a
  , recordedAt :: UTCTime
  } deriving (Show, Functor)

data Catalog = Catalog
  { products :: M.Map SKU Product
  , entries :: [Journal Event]
  } deriving (Show)

empty :: Catalog
empty = Catalog M.empty []

checkQuantity :: Quantity -> Either InventoryError Int
checkQuantity (Quantity count)
  | count > 0 = Right count
  | otherwise = Left InvalidQuantity

lookupProduct :: SKU -> Catalog -> Either InventoryError Product
lookupProduct key Catalog{products} =
  case M.lookup key products of
    Just product | active product -> Right product
    _ -> Left (Missing key)

applyEvent :: Event -> Catalog -> Either InventoryError Catalog
applyEvent (Register product) catalog@Catalog{products}
  | M.member (sku product) products = Left (Duplicate (sku product))
  | otherwise = Right catalog { products = M.insert (sku product) product products }
applyEvent (Receive key qty) catalog@Catalog{products} = do
  count <- checkQuantity qty
  product <- lookupProduct key catalog
  let Quantity old = quantity product
      updated = product { quantity = Quantity (old + count) }
  pure catalog { products = M.insert key updated products }
applyEvent (Ship key qty) catalog@Catalog{products} = do
  count <- checkQuantity qty
  product <- lookupProduct key catalog
  let Quantity old = quantity product
  if old < count
    then Left (Insufficient key)
    else pure catalog { products = M.insert key (product { quantity = Quantity (old - count) }) products }
applyEvent (Archive key) catalog@Catalog{products} = do
  product <- lookupProduct key catalog
  pure catalog { products = M.insert key (product { active = False }) products }

record :: UTCTime -> Event -> Catalog -> Either InventoryError Catalog
record now event catalog = do
  next <- applyEvent event catalog
  let number = case entries catalog of
        [] -> 1
        previous : _ -> revision previous + 1
  pure next { entries = Journal number event now : entries catalog }

transaction :: UTCTime -> [Event] -> Catalog -> Either InventoryError Catalog
transaction now events catalog = foldM (flip (record now)) catalog events

lowStock :: Quantity -> Catalog -> [Product]
lowStock threshold Catalog{products} =
  sortOn quantity [p | p <- M.elems products, active p, quantity p < threshold]

formatProduct :: Product -> T.Text
formatProduct Product{sku = SKU key, title, quantity = Quantity count} =
  T.unwords [key, title, T.pack (show count), "remaining"]

printResult :: Either InventoryError Catalog -> IO ()
printResult (Left err) = putStrLn ("Reservation error: " ++ show err)
printResult (Right catalog) = do
  T.putStrLn "Low stock report"
  mapM_ (T.putStrLn . formatProduct) (lowStock (Quantity 25) catalog)
  putStrLn ("Entries: " ++ show (length (entries catalog)))

main :: IO ()
main = do
  now <- getCurrentTime
  let key = SKU "A-204"
      second = SKU "B-15"
      events = [ Register (Product key "北区设备" (Quantity 30) True)
               , Register (Product second "Shelf bracket" (Quantity 12) True)
               , Ship key (Quantity 8)
               , Receive second (Quantity 4) ]
  printResult (transaction now events empty)
