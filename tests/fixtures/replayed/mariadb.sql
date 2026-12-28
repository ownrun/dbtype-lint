/*M!999999\- enable the sandbox mode */ 
SET @saved_cs_client     = @@character_set_client;
SET character_set_client = utf8mb4;
CREATE TABLE `base` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `state` varchar(12) NOT NULL,
  `size` int(11) DEFAULT NULL CHECK (`size` > 0),
  `flag` tinyint(1) NOT NULL DEFAULT 0,
  `code` varchar(9) DEFAULT NULL,
  `parent` int(11) DEFAULT NULL,
  `color` varchar(5) DEFAULT NULL CHECK (`color` = 'red'),
  `depth` bigint(20) unsigned NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`),
  KEY `up` (`parent`),
  KEY `by_size` (`size`),
  CONSTRAINT `CONSTRAINT_1` CHECK (`size` < 100),
  CONSTRAINT `CONSTRAINT_3` CHECK (`code` <> 'b'),
  CONSTRAINT `sized` CHECK (`size` > 5),
  CONSTRAINT `CONSTRAINT_2` CHECK (`code` <> 'c')
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
SET character_set_client = @saved_cs_client;
SET @saved_cs_client     = @@character_set_client;
SET character_set_client = utf8mb4;
CREATE TABLE `copies` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `state` varchar(10) NOT NULL CHECK (`state` in ('new','paid')),
  `size` int(11) DEFAULT NULL CHECK (`size` > 0),
  `code` varchar(9) DEFAULT NULL,
  `parent` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `by_state` (`state`),
  KEY `up` (`parent`),
  CONSTRAINT `sized` CHECK (`size` > 1),
  CONSTRAINT `CONSTRAINT_2` CHECK (`code` regexp '^[a-z]+$')
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_bin;
SET character_set_client = @saved_cs_client;
SET @saved_cs_client     = @@character_set_client;
SET character_set_client = utf8mb4;
CREATE TABLE `empty_ones` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `a` varchar(9) NOT NULL,
  `b` varchar(8) DEFAULT NULL,
  `f` varchar(9) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
SET character_set_client = @saved_cs_client;
SET @saved_cs_client     = @@character_set_client;
SET character_set_client = utf8mb4;
CREATE TABLE `kept` (
  `size` int(11) DEFAULT NULL,
  `twice` int(11) GENERATED ALWAYS AS (`size` * 2) STORED
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci WITH SYSTEM VERSIONING;
SET character_set_client = @saved_cs_client;
SET @saved_cs_client     = @@character_set_client;
SET character_set_client = utf8mb4;
CREATE TABLE `kinds` (
  `tiny_u` tinyint(3) unsigned DEFAULT NULL,
  `medium` mediumint(9) DEFAULT NULL,
  `whole_u` int(10) unsigned DEFAULT NULL,
  `big_u` bigint(20) unsigned DEFAULT NULL,
  `bin` varbinary(20) DEFAULT NULL,
  `day` date DEFAULT NULL,
  `key_` uuid DEFAULT NULL,
  `status` enum('a','b','c') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'b',
  `yes` tinyint(1) NOT NULL DEFAULT 1
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_uca1400_ai_ci;
SET character_set_client = @saved_cs_client;
