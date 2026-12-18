package demo.report

import scala.util.{Try, Success, Failure}

final case class Row(region: String, category: String, count: Int)

sealed trait RowError derives CanEqual
case object MissingColumn extends RowError
case class InvalidCount(value: String) extends RowError

object Reader:
  def parse(line: String): Either[RowError, Row] =
    line.split("\t", -1) match
      case Array(region, category, count) =>
        count.toIntOption.filter(_ >= 0)
          .map(value => Row(region, category, value))
          .toRight(InvalidCount(count))
      case _ => Left(MissingColumn)

  def all(input: String): (Vector[Row], Vector[(Int, RowError)]) =
    val indexed = input.linesIterator.zipWithIndex.map { (line, index) =>
      parse(line).left.map(error => (index + 1, error))
    }.toVector
    val rows = indexed.collect { case Right(row) => row }
    val errors = indexed.collect { case Left(error) => error }
    (rows, errors)

case class Group(region: String, totals: Map[String, Long]):
  def summary: Long = totals.values.sum

object Aggregation:
  def group(rows: Iterable[Row]): List[Group] =
    rows.groupBy(_.region).iterator.map { (region, rows) =>
      Group(region, rows.groupMapReduce(_.category)(_.count.toLong)(_ + _))
    }.toList.sortBy(_.region)

  def render(groups: List[Group]): String =
    val columns = List("Region", "Total", "Categories")
    val header = columns.mkString("| ", " | ", " |")
    val divider = columns.map(_ => "---").mkString("| ", " | ", " |")
    val body = groups.map { group =>
      val details = group.totals.toSeq.sortBy(_._1).map { (key, count) => s"$key=$count" }
      s"| ${group.region} | ${group.summary} | ${details.mkString(", ")} |"
    }
    (header :: divider :: body).mkString("\n")

@main def parseReport(): Unit =
  val source = """北仓	accepted	11
                 |South	delayed	2
                 |North	accepted	7
                 |invalid	accepted	-3""".stripMargin
  val (rows, errors) = Reader.all(source)
  errors.foreach { (line, error) => println(s"$line: $error") }
  println(Aggregation.render(Aggregation.group(rows)))
