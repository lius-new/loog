{-# LANGUAGE OverloadedStrings #-}
{-# LANGUAGE TupleSections #-}

module Telemetry where

import Data.Either (partitionEithers)
import Data.List (sortOn)
import qualified Data.Map.Strict as M
import Data.Maybe (mapMaybe)
import qualified Data.Text as T
import Text.Read (readMaybe)

data Unit = Celsius | Volts | Percent deriving (Eq, Ord, Show)
data Reading = Reading { sensor :: T.Text, reading :: Double, unit :: Unit }
  deriving (Show)
data Aggregate = Aggregate { count :: Int, total :: Double, peak :: Double }
  deriving (Show)

data ParseError = InvalidColumns T.Text | InvalidNumber T.Text | InvalidUnit T.Text
  deriving (Show, Eq)

parseUnit :: T.Text -> Either ParseError Unit
parseUnit "C" = Right Celsius
parseUnit "V" = Right Volts
parseUnit "%" = Right Percent
parseUnit other = Left (InvalidUnit other)

parseLine :: T.Text -> Either ParseError Reading
parseLine line = case T.splitOn ";" line of
  [name, value, unitText] -> do
    number <- maybe (Left (InvalidNumber value)) Right (readMaybe (T.unpack value))
    units <- parseUnit unitText
    pure (Reading name number units)
  _ -> Left (InvalidColumns line)

combine :: Aggregate -> Aggregate -> Aggregate
combine a b = Aggregate (count a + count b) (total a + total b) (max (peak a) (peak b))

summarize :: [Reading] -> M.Map (T.Text, Unit) Aggregate
summarize = M.fromListWith combine . map single
  where
    single entry = ((sensor entry, unit entry), Aggregate 1 (reading entry) (reading entry))

normalize :: Aggregate -> Maybe Double
normalize Aggregate { count = 0 } = Nothing
normalize aggregate = Just (total aggregate / fromIntegral (count aggregate))

data Report = Report
  { accepted :: [Reading]
  , rejected :: [ParseError]
  , summaries :: [((T.Text, Unit), Double)]
  } deriving (Show)

report :: T.Text -> Report
report source = Report good bad means
  where
    (bad, good) = partitionEithers (map parseLine (filter (not . T.null) (T.lines source)))
    means = sortOn fst $ mapMaybe (\(key, aggregate) -> (key,) <$> normalize aggregate)
      (M.toList (summarize good))

demo :: Report
demo = report "dock;23.7;C\ndock;24.3;C\nstation-北;12.2;V\nmissing"
