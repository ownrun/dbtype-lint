/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `base` (
  `id` int NOT NULL AUTO_INCREMENT,
  `state` varchar(10) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL,
  `size` int DEFAULT NULL,
  `flag` tinyint(1) NOT NULL DEFAULT '0',
  `parent` int DEFAULT NULL,
  `color` varchar(5) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL,
  `depth` bigint unsigned NOT NULL DEFAULT '1',
  PRIMARY KEY (`id`),
  KEY `up` (`parent`),
  KEY `sizes` (`size`),
  CONSTRAINT `base_chk_1` CHECK ((`state` in (_utf8mb4'new',_utf8mb4'paid'))),
  CONSTRAINT `base_chk_2` CHECK ((`size` < 100)),
  CONSTRAINT `base_chk_3` CHECK ((`color` = _utf8mb4'red')),
  CONSTRAINT `sized` CHECK ((`size` > 5))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
/*!40101 SET character_set_client = @saved_cs_client */;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `copied` (
  `id` int NOT NULL AUTO_INCREMENT,
  `state` varchar(10) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL,
  `size` int DEFAULT NULL,
  `parent` int DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `by_state` (`state`),
  KEY `up` (`parent`),
  CONSTRAINT `copied_chk_2` CHECK ((`size` < 100)) /*!80016 NOT ENFORCED */,
  CONSTRAINT `copied_chk_3` CHECK ((`size` > 0))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
/*!40101 SET character_set_client = @saved_cs_client */;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `days` (
  `at` int NOT NULL,
  `kind` enum('x','y') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci
/*!50100 PARTITION BY RANGE (`at`)
(PARTITION p0 VALUES LESS THAN (10) ENGINE = InnoDB,
 PARTITION p1 VALUES LESS THAN MAXVALUE ENGINE = InnoDB) */;
/*!40101 SET character_set_client = @saved_cs_client */;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `empty_ones` (
  `id` bigint NOT NULL AUTO_INCREMENT,
  `a` varchar(9) NOT NULL,
  `b` varchar(8) DEFAULT NULL,
  `f` varchar(9) DEFAULT NULL,
  `d` varchar(9) DEFAULT NULL,
  `e` varchar(9) DEFAULT NULL,
  `g` int DEFAULT NULL,
  `h` int NOT NULL DEFAULT '1',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `first_` (
  `b` varchar(3) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL,
  CONSTRAINT `first__chk_1` CHECK ((`b` = _utf8mb4'y'))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci;
/*!40101 SET character_set_client = @saved_cs_client */;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `fourth_` (
  `a` varchar(3) CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL,
  CONSTRAINT `fourth__chk_1` CHECK ((`a` = _utf8mb4'x')),
  CONSTRAINT `fourth__chk_2` CHECK ((`a` <> _utf8mb4'z'))
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci ROW_FORMAT=DYNAMIC;
/*!40101 SET character_set_client = @saved_cs_client */;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!50503 SET character_set_client = utf8mb4 */;
CREATE TABLE `kinds` (
  `tiny` tinyint DEFAULT NULL,
  `tiny_u` tinyint unsigned DEFAULT NULL,
  `small` smallint DEFAULT NULL,
  `small_u` smallint unsigned DEFAULT NULL,
  `medium` mediumint DEFAULT NULL,
  `medium_u` mediumint unsigned DEFAULT NULL,
  `whole` int DEFAULT NULL,
  `whole_u` int unsigned DEFAULT NULL,
  `big` bigint DEFAULT NULL,
  `big_u` bigint unsigned DEFAULT NULL,
  `bin` varbinary(20) DEFAULT NULL,
  `raw` binary(16) DEFAULT NULL,
  `blob_` blob,
  `long_` longblob,
  `day` date DEFAULT NULL,
  `amount` decimal(10,2) DEFAULT NULL,
  `name` varchar(20) CHARACTER SET ascii COLLATE ascii_bin DEFAULT NULL,
  `exact` varbinary(9) DEFAULT NULL,
  `status` enum('a','b','c') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'c',
  `yes` tinyint(1) NOT NULL DEFAULT '1'
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci COMMENT='all of them';
/*!40101 SET character_set_client = @saved_cs_client */;
